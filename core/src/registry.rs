use crate::config::Config;
use crate::discovery::{build_workers, provider_default_model};
use crate::harness::{infer_cost_tier, model_cost_tier};
use crate::types::{
    DiscoveredWorker, DiscoveryData, KeyCostTier, KeyRpmMetric, RpmCheckResult, WorkerStatus,
};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct KeyState {
    pub name: String,
    pub provider: String,
    pub cost_tier: KeyCostTier,
    pub source: String,
    pub cooling_until: f64,
    pub inflight: usize,
    pub ok: usize,
    pub fail: usize,
    pub window: Vec<f64>,
    pub last_used_at: f64,
    pub observed_rpm_limit: Option<usize>,
    pub observed_rpm_remaining: Option<usize>,
    pub rate_reset_at: Option<f64>,
}

pub fn now_sec() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub struct RegistryInner {
    pub workers: Vec<DiscoveredWorker>,
    /// Workers named in `excluded_agents`: never auto-selected, but reachable when the caller pins
    /// them by id (`worker=claude`). Excluded means "not automatic", not "unusable".
    pub pinned_only: Vec<DiscoveredWorker>,
    pub keys: BTreeMap<String, KeyState>,
    pub down_workers: BTreeSet<String>,
    /// Worker cooldowns: worker_id -> cooling_until timestamp (seconds since epoch)
    pub worker_cooldowns: BTreeMap<String, f64>,
    pub consecutive_infra_failures: BTreeMap<String, usize>,
    pub rpm_limit: usize,
    pub provider_rpm_caps: BTreeMap<String, usize>,
    pub cooldown_s: u64,
    pub max_inflight: usize,
    pub default_worker: String,
}

#[derive(Clone)]
pub struct Registry {
    inner: Arc<Mutex<RegistryInner>>,
    store: Option<crate::storage::SqliteStore>,
}

pub struct LeaseGuard {
    registry: Registry,
    key_name: String,
    released: bool,
}

impl LeaseGuard {
    pub fn key_name(&self) -> &str {
        &self.key_name
    }

    pub fn complete(mut self, ok: bool, cooldown_override_s: Option<u64>) {
        self.registry
            .release_key(&self.key_name, ok, cooldown_override_s);
        self.released = true;
    }

    pub fn cancel(mut self) {
        if let Some(k) = self.registry.inner.lock().unwrap().keys.get_mut(&self.key_name) {
            k.inflight = k.inflight.saturating_sub(1);
        }
        self.released = true;
    }
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        if !self.released {
            self.registry.release_key(&self.key_name, false, Some(5));
        }
    }
}

fn build_key_state(
    name: &str,
    provider: &str,
    discovery: &DiscoveryData,
    cfg: &Config,
) -> KeyState {
    let tier = cfg
        .key_tiers
        .get(name)
        .or_else(|| cfg.key_tiers.get(provider))
        .map(|s| KeyCostTier::from_str(s))
        .or_else(|| {
            discovery
                .keychain_slots
                .iter()
                .find(|m| m.slot == name)
                .map(|m| KeyCostTier::from_str(&m.cost_tier))
        })
        .unwrap_or_else(|| infer_cost_tier(provider, Some(name)));

    let tier = model_cost_tier(provider, provider_default_model(discovery, provider), tier);

    let source = if name.starts_with("kc:") {
        "keychain".to_string()
    } else if let Some(rest) = name.strip_prefix("store:") {
        rest.split('|').next().unwrap_or("store").to_string()
    } else {
        "env".to_string()
    };

    KeyState {
        name: name.to_string(),
        provider: provider.to_string(),
        cost_tier: tier,
        source,
        cooling_until: 0.0,
        inflight: 0,
        ok: 0,
        fail: 0,
        window: Vec::new(),
        last_used_at: 0.0,
        observed_rpm_limit: None,
        observed_rpm_remaining: None,
        rate_reset_at: None,
    }
}

impl Registry {
    pub fn with_store(discovery: &DiscoveryData, cfg: &Config, store: crate::storage::SqliteStore) -> Self {
        let mut registry = Self::new(discovery, cfg);
        registry.store = Some(store);
        registry.refresh(discovery, cfg);
        registry
    }

    pub fn new(discovery: &DiscoveryData, cfg: &Config) -> Self {
        let excluded: BTreeSet<&str> = cfg.excluded_agents.iter().map(String::as_str).collect();
        let (mut workers, mut pinned_only) = {
            let all: Vec<DiscoveredWorker> = build_workers(discovery);
            let (held, auto): (Vec<_>, Vec<_>) =
                all.into_iter().partition(|w| excluded.contains(w.agent.as_str()));
            (auto, held)
        };
        // Owner-defined agents from config: opt-in per call (pin-only) unless the owner says otherwise.
        for (pin_only, w) in crate::discovery::build_custom_workers(&cfg.custom_agents) {
            if workers.iter().chain(pinned_only.iter()).any(|e| e.id == w.id) {
                continue;
            }
            if pin_only { pinned_only.push(w) } else { workers.push(w) }
        }
        let fix_tier = |mut w: DiscoveredWorker| {
            w.cost_tier = crate::agents::catalog_worker_cost_tier(
                &cfg.capabilities_catalog,
                &w.id,
                &w.agent,
                w.cost_tier,
            );
            w.cost_tier = model_cost_tier(&w.provider, w.model.as_deref(), w.cost_tier);
            w
        };
        workers = workers.into_iter().map(&fix_tier).collect();
        pinned_only = pinned_only.into_iter().map(&fix_tier).collect();
        workers.sort_by(|a, b| a.id.cmp(&b.id));
        pinned_only.sort_by(|a, b| a.id.cmp(&b.id));

        let mut provider_rpm_caps = cfg.provider_rpm.clone();
        for kc in &discovery.keychain_slots {
            if let Some(rpm) = kc.rpm_limit {
                provider_rpm_caps.insert(kc.provider.clone(), rpm);
            }
        }

        let mut keys = BTreeMap::new();
        for (provider, names) in &discovery.keys {
            for name in names {
                keys.insert(name.clone(), build_key_state(name, provider, discovery, cfg));
            }
        }

        Self {
            store: None,
            inner: Arc::new(Mutex::new(RegistryInner {
                workers,
                pinned_only,
                keys,
                down_workers: BTreeSet::new(),
                worker_cooldowns: BTreeMap::new(),
                consecutive_infra_failures: BTreeMap::new(),
                rpm_limit: cfg.rpm_per_key,
                provider_rpm_caps,
                cooldown_s: cfg.cooldown_s,
                max_inflight: cfg.max_inflight_per_key,
                default_worker: cfg.default_worker.clone(),
            })),
        }
    }

    pub fn refresh(&self, discovery: &DiscoveryData, cfg: &Config) {
        let mut guard = self.inner.lock().unwrap();
        let excluded: BTreeSet<&str> = cfg.excluded_agents.iter().map(String::as_str).collect();
        let (mut workers, mut pinned_only) = {
            let all: Vec<DiscoveredWorker> = build_workers(discovery);
            let (held, auto): (Vec<_>, Vec<_>) =
                all.into_iter().partition(|w| excluded.contains(w.agent.as_str()));
            (auto, held)
        };
        // Owner-defined agents from config: opt-in per call (pin-only) unless the owner says otherwise.
        for (pin_only, w) in crate::discovery::build_custom_workers(&cfg.custom_agents) {
            if workers.iter().chain(pinned_only.iter()).any(|e| e.id == w.id) {
                continue;
            }
            if pin_only { pinned_only.push(w) } else { workers.push(w) }
        }
        let fix_tier = |mut w: DiscoveredWorker| {
            w.cost_tier = crate::agents::catalog_worker_cost_tier(
                &cfg.capabilities_catalog,
                &w.id,
                &w.agent,
                w.cost_tier,
            );
            w.cost_tier = model_cost_tier(&w.provider, w.model.as_deref(), w.cost_tier);
            w
        };
        workers = workers.into_iter().map(&fix_tier).collect();
        pinned_only = pinned_only.into_iter().map(&fix_tier).collect();
        workers.sort_by(|a, b| a.id.cmp(&b.id));
        pinned_only.sort_by(|a, b| a.id.cmp(&b.id));
        guard.workers = workers;
        guard.pinned_only = pinned_only;
        guard.rpm_limit = cfg.rpm_per_key;
        for (prov, rpm) in &cfg.provider_rpm {
            guard.provider_rpm_caps.entry(prov.clone()).or_insert(*rpm);
        }
        for kc in &discovery.keychain_slots {
            if let Some(rpm) = kc.rpm_limit {
                guard.provider_rpm_caps.insert(kc.provider.clone(), rpm);
            }
        }
        guard.cooldown_s = cfg.cooldown_s;
        guard.max_inflight = cfg.max_inflight_per_key;
        guard.default_worker = cfg.default_worker.clone();
        let now = now_sec();
        guard.worker_cooldowns.retain(|_, until| *until > now);
        if let Some(store) = &self.store {
            match store.load_worker_cooldowns(now) {
                Ok(cooldowns) => {
                    for (id, until) in cooldowns {
                        let entry = guard.worker_cooldowns.entry(id).or_insert(until);
                        *entry = entry.max(until);
                    }
                }
                Err(error) => eprintln!("worker cooldown reload failed: {error}"),
            }
        }

        let mut live_names = BTreeSet::new();
        for (provider, names) in &discovery.keys {
            for name in names {
                live_names.insert(name.clone());
                let fresh = build_key_state(name, provider, discovery, cfg);
                guard
                    .keys
                    .entry(name.clone())
                    .and_modify(|k| {
                        k.cost_tier = fresh.cost_tier.clone();
                        k.source = fresh.source.clone();
                    })
                    .or_insert(fresh);
            }
        }
        guard.keys.retain(|k, _| live_names.contains(k));
        // Reuse the durable cooldown store for key and model scopes, too. No second
        // health database or scheduler: every selector consults this registry.
        let persisted = guard.worker_cooldowns.clone();
        for key in guard.keys.values_mut() {
            if let Some(until) = persisted.get(&format!("key:{}", key.name)) {
                key.cooling_until = key.cooling_until.max(*until);
            }
        }
    }

    pub fn set_rpm_limit(&self, target: &str, rpm: usize) -> bool {
        let clamped = rpm.clamp(5, 300);
        let mut guard = self.inner.lock().unwrap();
        if let Some(k) = guard.keys.get(target) {
            let prov = k.provider.clone();
            guard.provider_rpm_caps.insert(prov, clamped);
            return true;
        }
        let has_provider = guard.keys.values().any(|k| k.provider == target);
        if has_provider {
            guard.provider_rpm_caps.insert(target.to_string(), clamped);
            return true;
        }
        false
    }

    pub fn list_workers(&self) -> Vec<DiscoveredWorker> {
        self.inner.lock().unwrap().workers.clone()
    }

    /// Looks a worker up by id. Includes pin-only workers (`excluded_agents`), which are never
    /// returned by `list_workers` and so never auto-selected.
    pub fn find_worker(&self, id: &str) -> Option<DiscoveredWorker> {
        let guard = self.inner.lock().unwrap();
        guard
            .workers
            .iter()
            .chain(guard.pinned_only.iter())
            .find(|w| w.id == id)
            .cloned()
    }

    fn headroom_in(inner: &RegistryInner, provider: &str, now: f64) -> usize {
        inner
            .keys
            .values()
            .filter(|k| k.provider == provider)
            .map(|k| {
                if now < k.cooling_until {
                    return 0;
                }
                let rpm = inner
                    .provider_rpm_caps
                    .get(&k.provider)
                    .copied()
                    .unwrap_or(inner.rpm_limit);
                let used = k.window.iter().filter(|t| now - **t <= 60.0).count();
                let rpm_free = rpm.saturating_sub(used);
                let inflight_free = inner.max_inflight.saturating_sub(k.inflight);
                rpm_free.min(inflight_free)
            })
            .sum()
    }

    pub fn provider_headroom(&self, provider: &str) -> usize {
        let guard = self.inner.lock().unwrap();
        Self::headroom_in(&guard, provider, now_sec())
    }

    pub fn observe_rate_headers(
        &self,
        key_name: &str,
        limit: Option<usize>,
        remaining: Option<usize>,
        reset_after_s: Option<u64>,
    ) {
        let mut guard = self.inner.lock().unwrap();
        let now = now_sec();
        let mut provider_cap_update: Option<(String, usize)> = None;
        if let Some(k) = guard.keys.get_mut(key_name) {
            if let Some(lim) = limit {
                k.observed_rpm_limit = Some(lim);
                if lim > 0 {
                    provider_cap_update = Some((k.provider.clone(), lim.clamp(5, 300)));
                }
            }
            if let Some(rem) = remaining {
                k.observed_rpm_remaining = Some(rem);
                if rem == 0 {
                    let wait = reset_after_s.unwrap_or(15).max(1) as f64;
                    k.cooling_until = k.cooling_until.max(now + wait);
                }
            }
            if let Some(rs) = reset_after_s {
                k.rate_reset_at = Some(now + rs as f64);
            }
        }
        if let Some(key) = guard.keys.get(key_name).filter(|k| k.cooling_until > now) {
            let until = key.cooling_until;
            let scope = format!("key:{key_name}");
            guard.worker_cooldowns.insert(scope.clone(), until);
            if let Some(store) = &self.store {
                if let Err(error) = store.save_worker_cooldown(&scope, until) {
                    eprintln!("key cooldown persistence failed: {error}");
                }
            }
        }
        if let Some((prov, cap)) = provider_cap_update {
            let current = guard.provider_rpm_caps.get(&prov).copied().unwrap_or(guard.rpm_limit);
            if cap < current {
                guard.provider_rpm_caps.insert(prov, cap);
            }
        }
    }

    pub fn rpm_check(&self, provider: &str, db_counts: &BTreeMap<String, usize>) -> RpmCheckResult {
        let mut guard = self.inner.lock().unwrap();
        let now = now_sec();
        let mut keys_out = Vec::new();
        let mut total_limit = 0usize;
        let mut total_used = 0usize;
        let mut total_headroom = 0usize;
        let mut cooling_keys = 0usize;
        let mut min_wait_s: Option<u64> = None;

        let default_rpm = guard.rpm_limit;
        let max_inflight = guard.max_inflight;
        let caps = guard.provider_rpm_caps.clone();

        let mut matching: Vec<&mut KeyState> = guard
            .keys
            .values_mut()
            .filter(|k| provider == "all" || provider.is_empty() || k.provider == provider)
            .collect();

        matching.sort_by(|a, b| {
            a.last_used_at
                .total_cmp(&b.last_used_at)
                .then_with(|| a.name.cmp(&b.name))
        });

        let mut recommended: Option<(f64, String)> = None;

        for k in matching {
            k.window.retain(|t| now - *t <= 60.0);
            let cooling_left = if k.cooling_until > now {
                cooling_keys += 1;
                let left = (k.cooling_until - now).ceil() as u64;
                min_wait_s = Some(min_wait_s.map_or(left, |cur| cur.min(left)));
                left
            } else {
                0
            };
            let base_cap = caps.get(&k.provider).copied().unwrap_or(default_rpm);
            let effective_cap = k.observed_rpm_limit.map(|obs| base_cap.min(obs)).unwrap_or(base_cap);
            let mem_used = k.window.len();
            let db_used = db_counts.get(&k.name).copied().unwrap_or(0);
            let rpm_used = mem_used.max(db_used);
            let rpm_free = if cooling_left > 0 {
                0
            } else if let Some(obs_rem) = k.observed_rpm_remaining {
                effective_cap.saturating_sub(rpm_used).min(obs_rem)
            } else {
                effective_cap.saturating_sub(rpm_used)
            };
            let inflight_free = max_inflight.saturating_sub(k.inflight);
            let key_headroom = rpm_free.min(inflight_free);

            total_limit += effective_cap;
            total_used += rpm_used;
            total_headroom += key_headroom;

            if key_headroom > 0 {
                let candidate = (k.last_used_at, k.name.clone());
                if recommended
                    .as_ref()
                    .map(|(ts, _)| k.last_used_at < *ts)
                    .unwrap_or(true)
                {
                    recommended = Some(candidate);
                }
            }

            keys_out.push(KeyRpmMetric {
                key_name: k.name.clone(),
                provider: k.provider.clone(),
                rpm_limit: effective_cap,
                rpm_used,
                headroom: key_headroom,
                inflight: k.inflight,
                cooling_remaining_s: cooling_left,
                last_used_at: k.last_used_at,
                observed_rpm_limit: k.observed_rpm_limit,
                observed_rpm_remaining: k.observed_rpm_remaining,
            });
        }

        let wait_s = if total_headroom > 0 {
            0
        } else {
            min_wait_s.unwrap_or(15)
        };

        RpmCheckResult {
            allowed: total_headroom > 0,
            provider: if provider.is_empty() {
                "all".to_string()
            } else {
                provider.to_string()
            },
            rpm_limit: total_limit,
            rpm_used: total_used,
            headroom: total_headroom,
            cooling_keys,
            recommended_key: recommended.map(|(_, name)| name),
            recommended_wait_s: wait_s,
            keys: keys_out,
        }
    }

    pub fn default_worker(&self) -> String {
        self.inner.lock().unwrap().default_worker.clone()
    }

    pub fn select_best_worker_excluding_tier(
        &self,
        exclude: Option<&str>,
        allow_paid: bool,
    ) -> Option<DiscoveredWorker> {
        self.select_best_worker_excluding_tier_matching(exclude, allow_paid, None, |_| true)
    }

    pub fn select_best_worker_excluding_tier_matching(
        &self,
        exclude: Option<&str>,
        allow_paid: bool,
        model: Option<&str>,
        eligible: impl Fn(&DiscoveredWorker) -> bool,
    ) -> Option<DiscoveredWorker> {
        let guard = self.inner.lock().unwrap();
        let now = now_sec();
        let mut best: Option<(usize, DiscoveredWorker)> = None;
        for w in guard.workers.iter() {
            if guard.down_workers.contains(&w.id) {
                continue;
            }
            if let Some(&cooling_until) = guard.worker_cooldowns.get(&w.id) {
                if now < cooling_until {
                    continue;
                }
            }
            if exclude == Some(w.id.as_str()) {
                continue;
            }
            if guard.worker_cooldowns.get(&Self::model_scope(&w.id, model.or(w.model.as_deref())))
                .is_some_and(|until| now < *until) { continue; }
            if !allow_paid && model_cost_tier(&w.provider, model.or(w.model.as_deref()), w.cost_tier)
                == KeyCostTier::MeteredPaid {
                continue;
            }
            let keyed = w.agent == "pi" || w.key_name.is_some() || w.base_url.is_some();
            let routable = w.path.is_some() || (w.base_url.is_some() && w.model.is_some());
            if !routable || !eligible(w) {
                continue;
            }
            let headroom = if keyed { Self::headroom_in(&guard, &w.provider, now) } else { 1 };
            if headroom == 0 {
                continue;
            }
            let better = match &best {
                None => true,
                Some((h, b)) => headroom > *h || (headroom == *h && w.id < b.id),
            };
            if better {
                best = Some((headroom, w.clone()));
            }
        }
        best.map(|(_, w)| w)
    }

    pub fn select_best_worker_excluding(&self, exclude: Option<&str>) -> Option<DiscoveredWorker> {
        self.select_best_worker_excluding_tier(exclude, false)
    }

    pub fn mark_worker_down(&self, worker_id: &str, down: bool) {
        let mut guard = self.inner.lock().unwrap();
        if down {
            guard.down_workers.insert(worker_id.to_string());
        } else {
            guard.down_workers.remove(worker_id);
        }
    }

    pub fn is_worker_down(&self, worker_id: &str) -> bool {
        let guard = self.inner.lock().unwrap();
        guard.down_workers.contains(worker_id)
            || guard.worker_cooldowns.get(worker_id).is_some_and(|until| now_sec() < *until)
    }

    fn model_scope(worker_id: &str, model: Option<&str>) -> String {
        format!("model:{}", serde_json::json!([worker_id, model.unwrap_or("")]))
    }

    pub fn is_model_cooling(&self, worker_id: &str, model: Option<&str>) -> bool {
        self.inner.lock().unwrap().worker_cooldowns
            .get(&Self::model_scope(worker_id, model))
            .is_some_and(|until| now_sec() < *until)
    }

    pub fn mark_model_degraded(&self, worker_id: &str, model: Option<&str>) {
        self.mark_worker_degraded(&Self::model_scope(worker_id, model), 600);
    }

    pub fn mark_key_degraded(&self, key_name: &str, seconds: u64) {
        self.mark_worker_degraded(&format!("key:{key_name}"), seconds);
        let mut guard = self.inner.lock().unwrap();
        if let Some(key) = guard.keys.get_mut(key_name) {
            key.cooling_until = key.cooling_until.max(now_sec() + seconds as f64);
        }
    }

    /// Mark a worker as health-degraded for a short cooldown period.
    /// During cooldown, the worker will be excluded from selection.
    pub fn mark_worker_degraded(&self, worker_id: &str, cooldown_s: u64) {
        let mut guard = self.inner.lock().unwrap();
        let until = now_sec() + cooldown_s as f64;
        let until = *guard.worker_cooldowns.entry(worker_id.to_string())
            .and_modify(|previous| *previous = previous.max(until)).or_insert(until);
        if let Some(store) = &self.store {
            if let Err(error) = store.save_worker_cooldown(worker_id, until) {
                eprintln!("worker cooldown persistence failed: {error}");
            }
        }
    }

    /// Check if a worker is currently in cooldown.
    pub fn is_worker_in_cooldown(&self, worker_id: &str) -> bool {
        let guard = self.inner.lock().unwrap();
        let now = now_sec();
        guard
            .worker_cooldowns
            .get(worker_id)
            .is_some_and(|&until| now < until)
    }

    /// A non-infrastructure outcome breaks the consecutive-failure streak.
    pub fn record_worker_outcome(&self, worker_id: &str, infra_failure: bool) {
        let mut guard = self.inner.lock().unwrap();
        let count = guard.consecutive_infra_failures.entry(worker_id.to_string()).or_default();
        if infra_failure {
            *count += 1;
            if *count >= 3 {
                // Release the lock before using the shared cooldown helper.
                *count = 0;
                drop(guard);
                self.mark_worker_degraded(worker_id, 600);
            }
        } else {
            *count = 0;
        }
    }

    pub fn select_best_worker(&self) -> Option<DiscoveredWorker> {
        self.select_best_worker_excluding_tier(None, false)
    }

    pub fn find_fallback_worker(
        &self,
        exclude_keys: &BTreeSet<String>,
        prefer_provider: Option<&str>,
    ) -> Option<DiscoveredWorker> {
        let guard = self.inner.lock().unwrap();
        let now = now_sec();
        let routable: Vec<&DiscoveredWorker> = guard
            .workers
            .iter()
            .filter(|w| {
                if guard.down_workers.contains(&w.id)
                    || guard.worker_cooldowns.get(&w.id).is_some_and(|until| now < *until) {
                    return false;
                }
                if guard.worker_cooldowns.get(&Self::model_scope(&w.id, w.model.as_deref()))
                    .is_some_and(|until| now < *until) { return false; }
                let Some(slot) = &w.key_name else {
                    return false;
                };
                if exclude_keys.contains(slot) {
                    return false;
                }
                let Some(ks) = guard.keys.get(slot) else {
                    return false;
                };
                now >= ks.cooling_until && ks.inflight < guard.max_inflight
            })
            .collect();

        if let Some(prov) = prefer_provider {
            if let Some(same) = routable.iter().find(|w| w.provider == prov) {
                return Some((*same).clone());
            }
        }
        routable.first().map(|w| (*w).clone())
    }

    pub fn lease_guard(&self, prefer: Option<&str>, provider: Option<&str>) -> Result<LeaseGuard> {
        let key = self.lease_key_in(prefer, provider)?;
        Ok(LeaseGuard {
            registry: self.clone(),
            key_name: key,
            released: false,
        })
    }

    pub fn lease_key_in(&self, prefer: Option<&str>, provider: Option<&str>) -> Result<String> {
        let mut guard = self.inner.lock().unwrap();
        let now = now_sec();
        let max_inflight = guard.max_inflight;
        let default_rpm = guard.rpm_limit;
        let caps = guard.provider_rpm_caps.clone();

        let mut candidate_names: Vec<String> = guard
            .keys
            .values()
            .filter(|k| provider.map(|p| k.provider == p).unwrap_or(true))
            .map(|k| k.name.clone())
            .collect();

        candidate_names.sort_by(|a, b| {
            let ka = &guard.keys[a];
            let kb = &guard.keys[b];
            let a_pref = usize::from(prefer == Some(ka.name.as_str()));
            let b_pref = usize::from(prefer == Some(kb.name.as_str()));
            let a_cooling = usize::from(now < ka.cooling_until);
            let b_cooling = usize::from(now < kb.cooling_until);
            b_pref
                .cmp(&a_pref)
                .then(a_cooling.cmp(&b_cooling))
                .then(ka.inflight.cmp(&kb.inflight))
                .then(ka.fail.cmp(&kb.fail))
                .then(ka.window.len().cmp(&kb.window.len()))
                .then_with(|| ka.last_used_at.total_cmp(&kb.last_used_at))
                .then_with(|| ka.name.cmp(&kb.name))
        });

        for name in candidate_names {
            let k = guard.keys.get_mut(&name).unwrap();
            if now < k.cooling_until {
                continue;
            }
            let effective_rpm = caps.get(&k.provider).copied().unwrap_or(default_rpm);
            k.window.retain(|t| now - *t <= 60.0);
            if k.window.len() >= effective_rpm || k.inflight >= max_inflight {
                continue;
            }
            k.inflight += 1;
            k.last_used_at = now;
            k.window.push(now);
            return Ok(k.name.clone());
        }

        let total = guard
            .keys
            .values()
            .filter(|k| provider.map(|p| k.provider == p).unwrap_or(true))
            .count();
        let cooling: Vec<f64> = guard
            .keys
            .values()
            .filter(|k| provider.map(|p| k.provider == p).unwrap_or(true))
            .filter(|k| now < k.cooling_until)
            .map(|k| k.cooling_until - now)
            .collect();
        let cause = if total > 0 && cooling.len() == total {
            format!(
                "; all {total} key(s) in cooldown after upstream failures, next free in {:.0}s",
                cooling.iter().cloned().fold(f64::MAX, f64::min)
            )
        } else if !cooling.is_empty() {
            format!("; {}/{total} key(s) in cooldown, the rest at max_inflight or rpm_limit", cooling.len())
        } else {
            String::new()
        };
        bail!(
            "no free key (provider={}, max_inflight={}, rpm_limit={}){cause}",
            provider.unwrap_or("any"),
            max_inflight,
            provider.and_then(|p| caps.get(p).copied()).unwrap_or(default_rpm)
        );
    }

    /// Seconds until the first key of `provider` leaves cooldown, only when EVERY candidate key
    /// is cooling. `None` means a slot may free up sooner (inflight/rpm), so waiting is worthwhile.
    pub fn all_cooling_for(&self, provider: Option<&str>) -> Option<f64> {
        let guard = self.inner.lock().unwrap();
        let now = now_sec();
        let left: Vec<f64> = guard
            .keys
            .values()
            .filter(|k| provider.map(|p| k.provider == p).unwrap_or(true))
            .map(|k| k.cooling_until - now)
            .collect();
        (!left.is_empty() && left.iter().all(|l| *l > 0.0))
            .then(|| left.iter().cloned().fold(f64::MAX, f64::min))
    }

    /// Like `lease_guard`, but waits up to `wait` for a key to free up (inflight or rpm window)
    /// instead of failing at once. Gives up early when every key is cooling for longer than the
    /// remaining wait, and returns the last lease error (which names cooldown when that is the cause).
    pub async fn lease_guard_wait(
        &self,
        prefer: Option<&str>,
        provider: Option<&str>,
        wait: std::time::Duration,
    ) -> Result<LeaseGuard> {
        let deadline = std::time::Instant::now() + wait;
        loop {
            match self.lease_guard(prefer, provider) {
                Ok(g) => return Ok(g),
                Err(e) => {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        return Err(e);
                    }
                    if self.all_cooling_for(provider).is_some_and(|c| c > left.as_secs_f64()) {
                        return Err(e);
                    }
                    tokio::time::sleep(left.min(std::time::Duration::from_millis(100))).await;
                }
            }
        }
    }

    pub fn release_key(&self, name: &str, ok: bool, custom_cooldown_s: Option<u64>) {
        let mut guard = self.inner.lock().unwrap();
        let cooldown = custom_cooldown_s.unwrap_or(guard.cooldown_s);
        if let Some(k) = guard.keys.get_mut(name) {
            k.inflight = k.inflight.saturating_sub(1);
            if ok {
                k.ok += 1;
            } else {
                k.fail += 1;
                k.cooling_until = k.cooling_until.max(now_sec() + cooldown as f64);
            }
        }
        if !ok {
            if let Some(key) = guard.keys.get(name) {
                let until = key.cooling_until;
                let scope = format!("key:{name}");
                guard.worker_cooldowns.insert(scope.clone(), until);
                if let Some(store) = &self.store {
                    if let Err(error) = store.save_worker_cooldown(&scope, until) {
                        eprintln!("key cooldown persistence failed: {error}");
                    }
                }
            }
        }
    }

    pub fn clear_cooldown(&self, name: &str) -> bool {
        let mut guard = self.inner.lock().unwrap();
        if guard.keys.contains_key(name) {
            let scope = format!("key:{name}");
            if let Some(store) = &self.store {
                if let Err(error) = store.clear_worker_cooldown(&scope) {
                    eprintln!("key cooldown reset failed: {error}");
                    return false;
                }
            }
            guard.keys.get_mut(name).unwrap().cooling_until = 0.0;
            guard.worker_cooldowns.remove(&scope);
            return true;
        }
        false
    }

    pub fn total_rpm(&self) -> usize {
        let mut guard = self.inner.lock().unwrap();
        let now = now_sec();
        let mut total = 0;
        for k in guard.keys.values_mut() {
            k.window.retain(|t| now - *t <= 60.0);
            total += k.window.len();
        }
        total
    }

    pub fn key_status(&self) -> Vec<WorkerStatus> {
        let guard = self.inner.lock().unwrap();
        let now = now_sec();
        guard
            .keys
            .values()
            .map(|k| {
                let active_calls = k.window.iter().filter(|t| now - **t <= 60.0).count();
                let cooling_left = if k.cooling_until > now {
                    (k.cooling_until - now).ceil() as u64
                } else {
                    0
                };
                let status = if cooling_left > 0 {
                    "down"
                } else if k.inflight > 0 {
                    "active"
                } else {
                    "idle"
                };
                let rpm_limit = guard
                    .provider_rpm_caps
                    .get(&k.provider)
                    .copied()
                    .unwrap_or(guard.rpm_limit);
                WorkerStatus {
                    name: k.name.clone(),
                    status: status.to_string(),
                    calls_24h: active_calls,
                    ok_24h: k.ok,
                    key: Some(k.name.clone()),
                    provider: Some(k.provider.clone()),
                    cooling_remaining_s: cooling_left,
                    rpm_limit,
                    inflight: k.inflight,
                    cost_tier: Some(k.cost_tier.as_str().to_string()),
                    source: Some(k.source.clone()),
                    fail_count: k.fail,
                    last_used_at: Some(k.last_used_at),
                    observed_rpm_limit: k.observed_rpm_limit,
                    observed_rpm_remaining: k.observed_rpm_remaining,
                    success_rate_24h: None,
                    top_error_24h: None,
                    configured_model: None,
                    healthy: None,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Provider;

    #[test]
    fn model_and_key_cooldowns_survive_restart_without_poisoning_siblings() {
        let store = crate::storage::SqliteStore::open_in_memory().unwrap();
        let disc = sample_discovery();
        let cfg = Config::default();
        let first = Registry::with_store(&disc, &cfg, store.clone());
        let worker = first.find_worker("pi:nim").unwrap();
        first.mark_model_degraded(&worker.id, worker.model.as_deref());
        first.mark_key_degraded("NIM_1", 600);
        let restarted = Registry::with_store(&disc, &cfg, store.clone());
        assert!(restarted.is_model_cooling(&worker.id, worker.model.as_deref()));
        assert!(!restarted.is_model_cooling(&worker.id, Some("another-model")));
        assert!(!restarted.is_worker_down(&worker.id));
        assert_eq!(restarted.lease_key_in(None, Some("nim")).unwrap(), "NIM_2");
        assert!(restarted.key_status().iter().find(|k| k.name == "NIM_1").unwrap().cooling_remaining_s > 0);
        assert!(restarted.clear_cooldown("NIM_1"));
        let recovered = Registry::with_store(&disc, &cfg, store);
        assert_eq!(recovered.key_status().iter().find(|k| k.name == "NIM_1").unwrap().cooling_remaining_s, 0);
        assert!(recovered.is_model_cooling(&worker.id, worker.model.as_deref()));
    }

    #[test]
    fn automatic_fallback_can_use_a_local_cli_without_api_keys() {
        let mut disc = sample_discovery();
        disc.keys.clear();
        disc.providers.clear();
        disc.agents.push(crate::types::Agent { id: "codex".into(), path: Some("/bin/true".into()) });
        let mut cfg = Config::default();
        cfg.custom_agents = vec![custom("local-script", "/bin/echo", false)];
        let reg = Registry::new(&disc, &cfg);
        let fallback = reg.select_best_worker_excluding(Some("codex")).unwrap();
        assert_eq!(fallback.id, "local-script");
        reg.mark_model_degraded("local-script", None);
        assert!(reg.select_best_worker_excluding(Some("codex")).is_none());
        assert_eq!(reg.select_best_worker_excluding_tier_matching(Some("codex"), false,
            Some("different-model"), |_| true).unwrap().id, "local-script");
    }

    #[test]
    fn concurrent_lease_failure_cannot_shorten_auth_cooldown_and_rate_limits_persist() {
        let store = crate::storage::SqliteStore::open_in_memory().unwrap();
        let disc = sample_discovery();
        let cfg = Config::default();
        let reg = Registry::with_store(&disc, &cfg, store.clone());
        let lease = reg.lease_guard(Some("NIM_1"), Some("nim")).unwrap();
        reg.mark_key_degraded("NIM_1", 600);
        lease.complete(false, Some(20));
        assert!(reg.key_status().iter().find(|k| k.name == "NIM_1").unwrap().cooling_remaining_s > 590);
        reg.observe_rate_headers("NIM_2", Some(10), Some(0), Some(90));
        let restarted = Registry::with_store(&disc, &cfg, store);
        assert!(restarted.lease_guard(None, Some("nim")).is_err());
        assert!(restarted.key_status().iter().find(|k| k.name == "NIM_2").unwrap().cooling_remaining_s > 80);
    }

    #[test]
    fn fallback_cost_filter_uses_requested_model_instead_of_provider_default() {
        let mut disc = sample_discovery();
        disc.keys.clear();
        disc.keys.insert("openrouter".into(), vec!["CONTRACT_OR_KEY".into()]);
        disc.keychain_slots.push(crate::types::KeychainSlotMeta {
            slot: "CONTRACT_OR_KEY".into(), provider: "openrouter".into(), label: "fixture".into(),
            cost_tier: "metered_paid".into(), model: Some("openai/o3".into()),
            rpm_limit: None, base_url: None,
        });
        let reg = Registry::new(&disc, &Config::default());
        assert!(reg.select_best_worker_excluding_tier_matching(None, false,
            Some("openrouter/free"), |_| true).is_some());
        assert!(reg.select_best_worker_excluding_tier_matching(None, false,
            Some("openai/o3"), |_| true).is_none());
    }

    #[test]
    fn worker_cooldowns_persist_reload_and_expire() {
        let store = crate::storage::SqliteStore::open_in_memory().unwrap();
        let disc = sample_discovery();
        let cfg = Config::default();
        let first = Registry::with_store(&disc, &cfg, store.clone());
        first.mark_worker_degraded("pi:groq", 600);
        let second = Registry::with_store(&disc, &cfg, store.clone());
        assert!(second.is_worker_down("pi:groq"));
        first.mark_worker_degraded("pi:nim", 600);
        second.refresh(&disc, &cfg);
        assert!(second.is_worker_in_cooldown("pi:nim"));
        store.save_worker_cooldown("expired", now_sec() - 1.0).unwrap();
        second.refresh(&disc, &cfg);
        assert!(!store.load_worker_cooldowns(now_sec()).unwrap().contains_key("expired"));
        assert!(!second.is_worker_in_cooldown("expired"));
    }

    fn custom(id: &str, bin: &str, pin_only: bool) -> crate::config::CustomAgent {
        crate::config::CustomAgent {
            id: id.into(),
            bin: bin.into(),
            args: vec!["--message".into(), "{prompt}".into()],
            model_args: vec!["--model".into(), "{model}".into()],
            read_only_args: vec!["--dry".into()],
            write_access: true,
            cost_tier: None,
            pin_only,
        }
    }

    #[test]
    fn custom_agents_become_workers_without_code_changes() {
        let mut disc = sample_discovery();
        disc.agents.push(crate::types::Agent { id: "codex".into(), path: Some("/bin/true".into()) });
        let mut cfg = Config::default();
        cfg.custom_agents = vec![
            custom("myagent", "/bin/echo", true),
            custom("openagent", "/bin/echo", false),
            custom("ghost", "/definitely/not/installed", true),
            custom("codex", "/bin/echo", false),
        ];
        let reg = Registry::new(&disc, &cfg);
        // Pin-only agents resolve by id but are not in the auto pool.
        let w = reg.find_worker("myagent").expect("custom agent must resolve");
        assert!(w.write_access);
        assert_eq!(w.cost_tier, KeyCostTier::Local);
        assert!(reg.list_workers().iter().all(|w| w.id != "myagent"));
        // Opt-in-to-auto agents join the pool.
        assert!(reg.list_workers().iter().any(|w| w.id == "openagent"));
        // A missing executable never creates a phantom worker; a built-in id is never shadowed.
        assert!(reg.find_worker("ghost").is_none());
        assert_eq!(reg.find_worker("codex").and_then(|w| w.path).as_deref(), Some("/bin/true"));
        reg.refresh(&disc, &cfg);
        assert!(reg.find_worker("myagent").is_some());
    }

    #[test]
    fn custom_agent_args_expand_templates_and_always_carry_the_prompt() {
        let ca = custom("a", "/bin/echo", true);
        let cwd = std::path::Path::new("/tmp/w");
        let plain = crate::discovery::custom_agent_args(&ca, None, cwd, false, "do it");
        assert_eq!(plain, vec!["--message", "do it"]);
        let full = crate::discovery::custom_agent_args(&ca, Some("m1"), cwd, true, "do it");
        assert_eq!(full, vec!["--message", "do it", "--model", "m1", "--dry"]);
        // No {prompt} anywhere: the prompt is appended so the task is never dropped.
        let bare = crate::config::CustomAgent {
            id: "b".into(), bin: "/bin/echo".into(), args: vec!["--yes".into(), "--dir={cwd}".into()],
            ..Default::default()
        };
        let args = crate::discovery::custom_agent_args(&bare, None, cwd, false, "task");
        assert_eq!(args, vec!["--yes", "--dir=/tmp/w", "task"]);
    }

    #[test]
    fn excluded_agents_are_pinnable_but_never_listed_for_auto_selection() {
        let mut disc = sample_discovery();
        disc.agents.push(crate::types::Agent {
            id: "claude".into(),
            path: Some("/bin/true".into()),
        });
        let cfg = Config::default();
        assert!(cfg.excluded_agents.iter().any(|a| a == "claude"));
        let reg = Registry::new(&disc, &cfg);
        // Auto-selection pool never contains it.
        assert!(reg.list_workers().iter().all(|w| w.agent != "claude"));
        // An explicit pin by id still resolves it, as a local (non-metered) CLI worker.
        let w = reg.find_worker("claude").expect("explicit pin must resolve");
        assert_eq!(w.agent, "claude");
        assert_eq!(w.cost_tier, KeyCostTier::Local);
        // Refresh keeps the same contract.
        reg.refresh(&disc, &cfg);
        assert!(reg.list_workers().iter().all(|w| w.agent != "claude"));
        assert!(reg.find_worker("claude").is_some());
    }

    fn sample_discovery() -> DiscoveryData {
        let mut keys = BTreeMap::new();
        keys.insert("nim".into(), vec!["NIM_1".into(), "NIM_2".into()]);
        keys.insert("groq".into(), vec!["GROQ_API_KEY".into()]);
        let mut providers = BTreeMap::new();
        providers.insert(
            "nim".into(),
            Provider {
                id: "nim".into(),
                base_url: "https://integrate.api.nvidia.com/v1".into(),
                style: Some("openai".into()),
            },
        );
        DiscoveryData {
            agents: vec![],
            keys,
            providers,
            library_dirs: vec![],
            ssh_hosts: vec![],
            git_projects: vec![],
            browsers: vec![],
            stores: vec![],
            keychain_slots: vec![],
        }
    }

    #[test]
    fn infra_streak_cools_worker_and_all_selection_paths_recover_after_expiry() {
        let disc = sample_discovery();
        let cfg = Config::default();
        let reg = Registry::new(&disc, &cfg);
        for _ in 0..2 { reg.record_worker_outcome("pi:groq", true); }
        assert!(!reg.is_worker_in_cooldown("pi:groq"));
        reg.record_worker_outcome("pi:groq", true);
        assert!(reg.is_worker_in_cooldown("pi:groq"));
        assert!(reg.is_worker_down("pi:groq"));
        let until = reg.inner.lock().unwrap().worker_cooldowns["pi:groq"];
        assert!((599.0..=600.0).contains(&(until - now_sec())));
        reg.refresh(&disc, &cfg);
        assert!(reg.is_worker_in_cooldown("pi:groq"));
        assert_ne!(reg.select_best_worker_excluding_tier(None, false).unwrap().id, "pi:groq");
        reg.mark_worker_down("pi:nim", true);
        assert!(reg.select_best_worker().is_none());
        assert!(reg.find_fallback_worker(&BTreeSet::new(), Some("groq")).is_none());
        reg.inner.lock().unwrap().worker_cooldowns.insert("pi:groq".into(), now_sec() - 1.0);
        assert!(!reg.is_worker_in_cooldown("pi:groq"));
        assert_eq!(reg.select_best_worker_excluding_tier(None, false).unwrap().id, "pi:groq");
    }

    #[test]
    fn non_infra_outcomes_break_the_failure_streak() {
        let reg = Registry::new(&sample_discovery(), &Config::default());
        for _ in 0..2 { reg.record_worker_outcome("pi:groq", true); }
        reg.record_worker_outcome("pi:groq", false);
        for _ in 0..2 { reg.record_worker_outcome("pi:groq", true); }
        assert!(!reg.is_worker_in_cooldown("pi:groq"));
        reg.record_worker_outcome("pi:groq", true);
        assert!(reg.is_worker_in_cooldown("pi:groq"));
    }

    #[test]
    fn openrouter_key_pool_and_workers_use_model_tier_on_new_and_refresh() {
        let mut disc = sample_discovery();
        disc.keys.clear();
        let names = vec!["OPENROUTER_API_KEY".to_string(), "store:.local/share/kilo/auth.json|openrouter.key".to_string()];
        disc.keys.insert("openrouter".into(), names.clone());
        let mut cfg = Config::default();
        let defaults = Registry::new(&disc, &cfg);
        assert!(defaults.key_status().iter().all(|k| k.cost_tier.as_deref() == Some("free_tier")));
        cfg.key_tiers.insert("openrouter".into(), "free_tier".into());
        cfg.capabilities_catalog.workers.push(serde_json::from_value(serde_json::json!({
            "id": "pi:openrouter", "cost_tier": "free_tier"
        })).unwrap());
        let reg = Registry::new(&disc, &cfg);
        assert!(reg.key_status().iter().all(|k| k.cost_tier.as_deref() == Some("free_tier")));
        for (model, expected) in [
            ("nvidia/nemotron-3.5-super-vl:free", KeyCostTier::FreeTier),
            ("openrouter/free", KeyCostTier::FreeTier),
            ("openai/gpt-4o", KeyCostTier::MeteredPaid),
        ] {
            let stale = if expected == KeyCostTier::FreeTier { "metered_paid" } else { "free_tier" };
            cfg.key_tiers.insert("openrouter".into(), stale.into());
            cfg.capabilities_catalog.workers[0].cost_tier = Some(stale.into());
            disc.keychain_slots = vec![crate::types::KeychainSlotMeta {
                slot: names[1].clone(), provider: "openrouter".into(), label: "test".into(),
                cost_tier: "metered_paid".into(), rpm_limit: None, base_url: None,
                model: Some(model.into()),
            }];
            for registry in [Registry::new(&disc, &cfg), { reg.refresh(&disc, &cfg); reg.clone() }] {
                for key in registry.key_status() {
                    assert_eq!(key.cost_tier.as_deref(), Some(expected.as_str()), "{model}: {}", key.name);
                }
                assert_eq!(registry.find_worker("pi:openrouter").unwrap().cost_tier, expected, "{model}");
            }
        }
    }

    #[test]
    fn raii_lease_guard_releases_on_drop() {
        let reg = Registry::new(&sample_discovery(), &Config::default());
        {
            let guard = reg.lease_guard(Some("NIM_1"), Some("nim")).unwrap();
            assert_eq!(guard.key_name(), "NIM_1");
            let status = reg.key_status();
            assert_eq!(
                status.iter().find(|k| k.name == "NIM_1").unwrap().status,
                "active"
            );
        }
        let after = reg.key_status();
        assert_eq!(
            after.iter().find(|k| k.name == "NIM_1").unwrap().status,
            "down"
        );
    }

    #[tokio::test]
    async fn single_key_pool_serves_four_waiters_sequentially() {
        let mut cfg = Config::default();
        cfg.max_inflight_per_key = 1;
        let reg = Registry::new(&sample_discovery(), &cfg);
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let reg = reg.clone();
                tokio::spawn(async move {
                    let g = reg
                        .lease_guard_wait(None, Some("groq"), std::time::Duration::from_secs(10))
                        .await
                        .expect("waiter must get the key once it frees");
                    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                    g.complete(true, None);
                })
            })
            .collect();
        for h in handles {
            h.await.unwrap();
        }
        assert_eq!(reg.key_status().iter().find(|k| k.name == "GROQ_API_KEY").unwrap().ok_24h, 4);
    }

    #[tokio::test]
    async fn cooling_pool_fails_fast_and_names_cooldown() {
        let reg = Registry::new(&sample_discovery(), &Config::default());
        let g = reg.lease_guard(None, Some("groq")).unwrap();
        g.complete(false, Some(120));
        let started = std::time::Instant::now();
        let err = reg
            .lease_guard_wait(None, Some("groq"), std::time::Duration::from_secs(5))
            .await
            .err()
            .expect("cooling key cannot be leased");
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "must not wait out a long cooldown");
        assert!(err.to_string().contains("cooldown"), "{err}");
    }

    #[test]
    fn provider_scoped_lease_never_crosses_providers() {
        let reg = Registry::new(&sample_discovery(), &Config::default());
        assert!(reg.lease_key_in(None, Some("openai")).is_err());
        assert_eq!(reg.lease_key_in(None, Some("groq")).unwrap(), "GROQ_API_KEY");
    }

    #[test]
    fn provider_rpm_cap_updates_dynamically() {
        let reg = Registry::new(&sample_discovery(), &Config::default());
        assert!(reg.set_rpm_limit("groq", 15));
        let groq = reg
            .key_status()
            .into_iter()
            .find(|k| k.name == "GROQ_API_KEY")
            .unwrap();
        assert_eq!(groq.rpm_limit, 15);
    }

    #[test]
    fn lru_key_rotation_spreads_across_keys_and_tracks_rate_headers() {
        let reg = Registry::new(&sample_discovery(), &Config::default());
        let first = reg.lease_guard(None, Some("nim")).unwrap();
        let first_name = first.key_name().to_string();
        first.complete(true, None);
        std::thread::sleep(std::time::Duration::from_millis(2));
        let second = reg.lease_guard(None, Some("nim")).unwrap();
        let second_name = second.key_name().to_string();
        assert_ne!(first_name, second_name);
        second.complete(true, None);

        reg.observe_rate_headers(&first_name, Some(20), Some(0), Some(10));
        let check = reg.rpm_check("nim", &BTreeMap::new());
        assert!(check.allowed);
        assert_eq!(check.cooling_keys, 1);
        assert_eq!(check.recommended_key.as_deref(), Some(second_name.as_str()));
    }
}
