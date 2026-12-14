//! Global stall monitoring system: watches all active runs, kills stalled processes,
//! and reports stall events. Runs as a background task in the HTTP daemon.

use crate::storage::SqliteStore;
use crate::types::RunState;
use crate::cron::kill_os_pid;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use chrono::{Utc, DateTime};
use std::fs::OpenOptions;
use std::io::Write;

fn now_sec() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StallEvent {
    pub run_id: String,
    pub worker: String,
    pub reason: String,
    pub idle_s: u64,
    pub age_s: u64,
    pub killed: bool,
    pub timestamp: f64,
}

#[derive(Debug, Clone)]
pub struct StallMonitorConfig {
    pub default_stall_s: u64,
    pub default_cap_s: u64,
    pub scan_interval_s: u64,
    pub min_idle_s: u64,
}

impl Default for StallMonitorConfig {
    fn default() -> Self {
        Self {
            default_stall_s: 120,
            default_cap_s: 3600,
            scan_interval_s: 2,
            min_idle_s: 30,
        }
    }
}

/// Stall monitor holds only the components it needs (breaks circular dependency with AppState).
pub struct StallMonitor {
    store: SqliteStore,
    active_cancels: Arc<std::sync::Mutex<std::collections::HashMap<u32, tokio::sync::oneshot::Sender<()>>>>,
    config: StallMonitorConfig,
    events: std::sync::Mutex<Vec<StallEvent>>,
    max_events: usize,
}

impl StallMonitor {
    pub fn new(
        store: SqliteStore,
        active_cancels: Arc<std::sync::Mutex<std::collections::HashMap<u32, tokio::sync::oneshot::Sender<()>>>>,
        config: StallMonitorConfig,
    ) -> Self {
        Self {
            store,
            active_cancels,
            config,
            events: std::sync::Mutex::new(Vec::new()),
            max_events: 1000,
        }
    }

    fn record_event(&self, event: StallEvent) {
        let mut guard = self.events.lock().unwrap();
        guard.push(event);
        if guard.len() > self.max_events {
            let drain_count = guard.len() - self.max_events;
            guard.drain(0..drain_count);
        }
    }

    pub fn recent_events(&self, limit: usize) -> Vec<StallEvent> {
        let guard = self.events.lock().unwrap();
        let start = guard.len().saturating_sub(limit);
        guard[start..].to_vec()
    }

    pub fn scan_and_recover(&self) -> usize {
        let active = self.store.list_active_runs();
        if active.is_empty() {
            return 0;
        }

        let now = Utc::now();
        let mut killed = 0;

        for run in active {
            let activity_ref = run.last_activity_at.as_deref().unwrap_or(&run.created_at);
            let idle_s = DateTime::parse_from_rfc3339(activity_ref)
                .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds().max(0) as u64)
                .unwrap_or(0);
            let age_s = DateTime::parse_from_rfc3339(&run.created_at)
                .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds().max(0) as u64)
                .unwrap_or(idle_s);

            let cap_s = run.execution_timeout_s.unwrap_or(self.config.default_cap_s).clamp(5, 3600);
            let stall_s = self.config.default_stall_s;

            let hard_expired = age_s >= cap_s as u64;
            let timed_out = idle_s > stall_s.max(cap_s as u64 / 10);
            let dead_pid = run.os_pid.map(|pid| pid > 0 && !is_os_pid_alive(pid)).unwrap_or(false);

            if hard_expired || timed_out || dead_pid {
                let reason = if hard_expired {
                    format!("hard execution cap exceeded {}s", cap_s)
                } else if dead_pid {
                    "worker OS pid exited without completion".to_string()
                } else {
                    format!("idle for {}s (stall threshold {}s)", idle_s, stall_s)
                };

                if let Some(os_pid) = run.os_pid {
                    if os_pid > 0 {
                        let _ = kill_os_pid(os_pid);
                    }
                }

                let pid = run.pid.unwrap_or(0);
                if pid > 0 {
                    let mut cancels = self.active_cancels.lock().unwrap();
                    if let Some(tx) = cancels.remove(&pid) {
                        let _ = tx.send(());
                    }
                }

                self.store.set_run_failure_class(&run.id, Some("execution_cap".into()));
                self.store.finish_run(
                    &run.id,
                    RunState::Failed,
                    Some(age_s.max(1) as u64 * 1000),
                    Some(false),
                    Some(format!("stall_monitor: {reason}")),
                    None,
                    None,
                    None,
                );

                self.record_event(StallEvent {
                    run_id: run.id.clone(),
                    worker: run.worker.clone(),
                    reason,
                    idle_s,
                    age_s: age_s as u64,
                    killed: true,
                    timestamp: now_sec(),
                });

                killed += 1;
            }
        }

        killed
    }

    pub async fn run_background(self: Arc<StallMonitor>) {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(self.config.scan_interval_s));
        loop {
            interval.tick().await;
            let killed = self.scan_and_recover();
            if killed > 0 {
                log_event("stall_monitor_kills", serde_json::json!({ "killed": killed }));
            }
        }
    }
}

fn log_event(name: &str, data: serde_json::Value) {
    let home = std::env::var("HOME").unwrap_or_default();
    let log_dir = std::path::Path::new(&home).join(".lingonberry/logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let path = log_dir.join("stall_monitor.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(
            f,
            "{{\"ts\":{},\"event\":\"{}\",\"data\":{}}}",
            now_sec(),
            name,
            serde_json::to_string(&data).unwrap_or_default()
        );
    }
}

fn is_os_pid_alive(pid: u32) -> bool {
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.process(sysinfo::Pid::from_u32(pid)).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stall_monitor_config_defaults() {
        let cfg = StallMonitorConfig::default();
        assert_eq!(cfg.default_stall_s, 120);
        assert_eq!(cfg.default_cap_s, 3600);
        assert_eq!(cfg.scan_interval_s, 2);
        assert_eq!(cfg.min_idle_s, 30);
    }
}
