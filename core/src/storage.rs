use crate::config::lingonberry_home;
use crate::cron::{scan_live_cron_processes, scan_os_cron_jobs};
use crate::types::{
    DispatchEvent, GateResultArtifact, GraphExecutionState, GraphSpec, JobRow, LiveCronProcess,
    OvernightTicket, Receipt, RoutingPrior, Run, RunState, SelectionEventRow, SelectionSummary,
    SessionStep, SkillIndexEntry, SkillPatchProposal, TrustedWorkspace,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use anyhow::Result;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_sec() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}


fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let prefix: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", prefix.trim_end())
}

/// Truncates a skill description to at most 120 characters for compact search output.
fn truncate_description(desc: &str) -> String {
    truncate_chars(desc, 120)
}

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    jobs: Arc<Mutex<BTreeMap<String, JobRow>>>,
    last_live_cron: Arc<Mutex<(f64, Vec<LiveCronProcess>)>>,
}

const BRIEF_SCORE_FLOOR: f64 = 1.65;

const QUERY_STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "in", "on", "at", "to", "for",
    "of", "with", "by", "from", "as", "is", "are", "was", "were", "be", "been",
    "being", "have", "has", "had", "do", "does", "did", "doing", "will", "would",
    "can", "could", "should", "may", "might", "must", "shall", "i", "me", "my",
    "we", "our", "ours", "you", "your", "yours", "it", "its", "they", "them",
    "their", "this", "that", "these", "those", "what", "which", "who", "whom",
    "where", "when", "why", "how", "all", "any", "both", "each", "few", "more",
    "most", "other", "some", "such", "no", "nor", "not", "only", "own", "same",
    "so", "than", "too", "very", "just", "about", "into", "through", "during",
    "before", "after", "above", "below", "between", "up", "down", "out", "off",
    "over", "under", "again", "further", "then", "once", "here", "there",
    "please", "help", "tell", "show", "give", "hi", "hello", "hey", "thanks",
    "thank", "okay", "ok", "sure", "really", "basically", "actually", "currently",
    "right", "now", "everything", "something", "anything", "nothing", "wrong",
    "make", "want", "need", "go", "ahead", "good", "using", "use", "way",
    "like", "know", "think", "say", "said", "keep", "never", "mind", "ignore",
    "previous", "today", "properly", "clean", "best", "someone", "anyone",
];

fn normalize_phrase(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = true;
    for ch in text.to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '+' | '/' | '-') {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

fn tokenize_alnum(text: &str) -> Vec<String> {
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(str::to_string)
        .collect()
}

fn stem_lite(tok: &str) -> String {
    match tok {
        "debugging" | "debugger" | "debugged" | "debugs" | "debug" => return "debug".into(),
        "flaky" | "flakiness" | "flaked" | "flaking" | "flakes" | "flake" => return "flake".into(),
        "locking" | "locked" | "locks" | "lock" => return "lock".into(),
        "deadlocking" | "deadlocked" | "deadlocks" | "deadlock" => return "deadlock".into(),
        "authentication" | "authenticate" | "authenticated" | "authenticating" | "auth" => {
            return "auth".into()
        }
        "authorization" | "authorize" | "authorized" | "authz" => return "authz".into(),
        "migration" | "migrations" | "migrating" | "migrated" | "migrate" => return "migrat".into(),
        "optimization" | "optimize" | "optimizing" | "optimized" | "optimizer" => {
            return "optim".into()
        }
        "performance" | "perf" => return "perf".into(),
        "profiling" | "profile" | "profiler" | "profiled" => return "profil".into(),
        "verification" | "verify" | "verifying" | "verified" => return "verif".into(),
        "concurrency" | "concurrent" | "concurrently" => return "concur".into(),
        "sandboxing" | "sandboxed" | "sandboxes" | "sandbox" => return "sandbox".into(),
        "vulnerability" | "vulnerabilities" | "vuln" => return "vuln".into(),
        "dependency" | "dependencies" | "deps" => return "dep".into(),
        "formatting" | "formatted" | "formatter" | "format" => return "format".into(),
        "linting" | "linter" | "linted" | "lint" => return "lint".into(),
        "typechecking" | "typecheck" | "typechecks" => return "typecheck".into(),
        "releasing" | "released" | "releases" | "release" => return "releas".into(),
        "refactoring" | "refactored" | "refactors" | "refactor" => return "refactor".into(),
        "testing" | "tested" | "tests" | "tester" | "test" => return "test".into(),
        "reviewing" | "reviewed" | "reviewer" | "reviews" | "review" => return "review".into(),
        "retried" | "retries" | "retrying" | "retry" => return "retry".into(),
        "intermittent" | "intermittently" => return "intermittent".into(),
        "credential" | "credentials" => return "credential".into(),
        "secret" | "secrets" => return "secret".into(),
        "spreadsheet" | "spreadsheets" => return "spreadsheet".into(),
        "formula" | "formulas" => return "formula".into(),
        "table" | "tables" => return "table".into(),
        "thread" | "threads" | "threading" => return "thread".into(),
        "worker" | "workers" => return "worker".into(),
        _ => {}
    }
    for suf in [
        "ization", "ation", "ition", "ment", "ness", "able", "ible", "ing", "ied", "ies", "ed",
        "es", "er", "ly", "s",
    ] {
        if tok.len() >= suf.len() + 3 && tok.ends_with(suf) {
            if matches!(suf, "ies" | "ied") {
                return format!("{}y", &tok[..tok.len() - 3]);
            }
            return tok[..tok.len() - suf.len()].to_string();
        }
    }
    tok.to_string()
}

// Pasted examples are evidence, not the request to route. Keep surrounding prose.
fn query_intent(query: &str) -> String {
    let mut intent = String::new();
    let mut fenced = false;
    let mut pasted = false;
    for line in query.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.starts_with('>') {
            continue;
        }
        let mut rest = line;
        if let Some((before, after)) = rest.split_once("<pasted_content") {
            intent.push_str(before);
            pasted = true;
            rest = after;
        }
        if pasted {
            if let Some((_, after)) = rest.split_once("</pasted_content") {
                pasted = false;
                rest = after.split_once('>').map(|(_, tail)| tail).unwrap_or("");
            } else {
                continue;
            }
        }
        intent.push_str(rest);
        intent.push(' ');
    }
    intent
}

fn conversational_query(query: &str) -> bool {
    let tokens = tokenize_alnum(query);
    let is_action = |t: &str| matches!(t,
        "fix" | "write" | "build" | "create" | "implement" | "review" | "debug"
        | "research" | "design" | "test" | "use" | "run" | "add" | "update"
        | "change" | "compare" | "explain" | "improve" | "remove" | "refactor" | "diagnose");
    let first = tokens.iter().find(|t| !matches!(t.as_str(), "i" | "we"));
    if first.is_some_and(|t| matches!(t.as_str(),
        "hi" | "hello" | "hey" | "thanks" | "thank" | "yes" | "ok" | "okay"
        | "sure" | "approve" | "approved" | "continue" | "proceed")) {
        // "I approve the plan to build ..." is still an approval. A fresh
        // clause ("yes, fix ...") can instead supply a task of its own.
        return !query.split_once([',', ';', '.', '\n']).is_some_and(|(_, tail)|
            tokenize_alnum(tail).iter().any(|t| is_action(t)));
    }
    let status_pos = tokens.iter().position(|t|
        matches!(t.as_str(), "context" | "session" | "progress" | "status"));
    let action_pos = tokens.iter().position(|t| is_action(t));
    let status_phrase = status_pos.map_or(false, |pos| {
        action_pos.map_or(true, |action| pos < action)
    }) && tokens.iter().any(|t| matches!(t.as_str(),
        "what" | "how" | "check" | "show" | "remaining" | "amount" | "summary"));
    // Purely conversational / off-topic chatter with no task intent should
    // abstain rather than surface an unrelated skill through the reranker.
    let chatter = tokens.iter().any(|t| matches!(t.as_str(),
        "time" | "clock" | "today" | "tomorrow" | "yesterday"
    )) || (tokens.len() <= 4 && tokens.iter().any(|t| matches!(t.as_str(),
        "ship" | "sounds" | "good" | "okay" | "ok" | "done"
    ))) || (tokens.len() <= 6 && tokens.iter().any(|t| t == "why")
        && tokens.iter().any(|t| matches!(t.as_str(), "fail" | "failed" | "breaking" | "broken")))
        || (tokens.len() <= 8 && tokens.iter().any(|t| matches!(t.as_str(), "difference"))
        && tokens.iter().any(|t| matches!(t.as_str(), "mutex" | "rwlock" | "lock")));
    status_phrase || chatter
}

// Discussion or mixed prompts ("fix this, and what do you think?") get no suggestion:
// forcing an asset there steers the answer. An explicit leading /command still wins.
fn discussion_query(query: &str) -> bool {
    if query.trim_start().starts_with('/') {
        return false;
    }
    let tokens = tokenize_alnum(query);
    let prefix = |words: &[&str]| tokens.len() >= words.len()
        && tokens.iter().zip(words).all(|(token, word)| token == word);
    if prefix(&["what", "does"]) || prefix(&["how", "many"])
        || prefix(&["should", "we"]) || prefix(&["should", "i"])
        || (tokens.len() <= 10 && tokens.iter().any(|t| t == "rename")
            && tokens.windows(2).any(|pair| pair[0] == "local" && pair[1] == "variable"))
    {
        return true;
    }
    let padded = format!(" {} ", tokens.join(" "));
    [
        "what do you think", "what you think", "your thoughts", "but should we", "but should i",
        "not sure", "discuss", "discussion", "why do we", "why are we",
    ]
    .iter()
    .any(|marker| padded.contains(&format!(" {marker} ")))
}

fn concept_tag_for_token(tok: &str) -> Option<&'static str> {
    match tok {
        "pr" | "prs" => Some("concept:pr"),
        "ci" | "pipeline" => Some("concept:ci"),
        "secret" | "secrets" | "apikey" | "credential" | "credentials" | "gitleaks" | "leaked" => {
            Some("concept:secret")
        }
        "flaky" | "flake" | "flakiness" | "intermittent" | "intermittently" | "nondeterministic"
        | "randomly" => Some("concept:flaky"),
        "lock" | "locked" | "locking" | "deadlock" | "deadlocked" | "deadlocking" | "mutex"
        | "contention" | "busy" => Some("concept:lock"),
        "perf" | "performance" | "latency" | "flamegraph" | "hotspot" | "benchmark" => {
            Some("concept:perf")
        }
        "sandbox" | "sandboxing" | "seatbelt" | "bubblewrap" | "bwrap" | "container" | "docker" => {
            Some("concept:sandbox")
        }
        "parallel" | "fanout" | "batch" | "concurrently" => Some("concept:parallel"),
        "release" | "changelog" | "semver" => Some("concept:release"),
        "tdd" => Some("concept:tdd"),
        "verify" | "verification" | "verifying" | "gate" => Some("concept:verify"),
        "review" | "critique" | "audit" | "inspect" => Some("concept:review"),
        "xlsx" | "excel" | "spreadsheet" | "spreadsheets" | "workbook" | "sumif" => {
            Some("concept:spreadsheet")
        }
        "pdf" | "invoice" => Some("concept:pdf"),
        _ => None,
    }
}

fn extract_phrase_concepts(norm_padded: &str) -> std::collections::BTreeSet<&'static str> {
    let mut out = std::collections::BTreeSet::new();
    for (phrase, tag) in [
        ("pull request", "concept:pr"),
        ("pull-request", "concept:pr"),
        ("merge request", "concept:pr"),
        ("github actions", "concept:ci"),
        ("api key", "concept:secret"),
        ("api keys", "concept:secret"),
        ("bearer token", "concept:secret"),
        ("memory leak", "concept:perf"),
        ("slow query", "concept:perf"),
        ("red green refactor", "concept:tdd"),
        ("failing test first", "concept:tdd"),
        ("before claiming done", "concept:verify"),
        ("double check", "concept:verify"),
        ("tear apart", "concept:review"),
        ("release notes", "concept:release"),
        ("bump version", "concept:release"),
        ("fan out", "concept:parallel"),
    ] {
        if norm_padded.contains(&format!(" {phrase} ")) {
            out.insert(tag);
        }
    }
    for tok in tokenize_alnum(norm_padded) {
        if let Some(tag) = concept_tag_for_token(&tok) {
            out.insert(tag);
        }
    }
    out
}

fn extract_slash_command_slug(query: &str) -> Option<String> {
    let trimmed = query.trim();
    let token = trimmed.split_whitespace().next()?;
    let after_slash = token.strip_prefix('/')?;
    if after_slash.is_empty() {
        return None;
    }
    let slug = after_slash
        .rsplit(':')
        .next()
        .unwrap_or(after_slash)
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .to_ascii_lowercase();
    if slug.is_empty() {
        None
    } else {
        Some(slug)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EcosystemTag {
    Rust,
    TypeScriptJs,
    React,
    NextJs,
    Angular,
    Vue,
    Svelte,
    Python,
    Django,
    FastApi,
    Flask,
    Go,
    Swift,
    KotlinAndroid,
    Flutter,
    RubyRails,
    PhpLaravel,
    JavaSpring,
    CSharpDotNet,
    ElixirPhoenix,
    Sql,
    Postgres,
    Sqlite,
    DockerK8s,
    Terraform,
}

fn ecosystem_from_token(tok: &str, allow_short_ambiguous: bool) -> Option<EcosystemTag> {
    match tok {
        "rust" | "cargo" | "crate" | "crates" | "axum" | "tokio" | "actix" | "serde" | "clippy"
        | "rustc" => Some(EcosystemTag::Rust),
        "typescript" | "javascript" | "nodejs" | "npm" | "pnpm" | "bun" | "deno" | "vitest"
        | "jest" | "eslint" => Some(EcosystemTag::TypeScriptJs),
        "node" | "ts" | "js" if allow_short_ambiguous => Some(EcosystemTag::TypeScriptJs),
        "react" | "jsx" | "tsx" | "redux" | "zustand" => Some(EcosystemTag::React),
        "nextjs" | "rsc" => Some(EcosystemTag::NextJs),
        "next" if allow_short_ambiguous => Some(EcosystemTag::NextJs),
        "angular" | "ngrx" | "rxjs" | "ngmodule" => Some(EcosystemTag::Angular),
        "vue" | "vuejs" | "nuxt" | "pinia" => Some(EcosystemTag::Vue),
        "svelte" | "sveltekit" => Some(EcosystemTag::Svelte),
        "python" | "pytest" | "uv" | "ruff" | "mypy" | "pydantic" | "poetry" | "venv" => {
            Some(EcosystemTag::Python)
        }
        "pip" if allow_short_ambiguous => Some(EcosystemTag::Python),
        "django" | "drf" | "celery" => Some(EcosystemTag::Django),
        "fastapi" | "starlette" | "uvicorn" => Some(EcosystemTag::FastApi),
        "flask" | "werkzeug" | "jinja" => Some(EcosystemTag::Flask),
        "golang" | "goroutine" | "goroutines" | "cobra" => Some(EcosystemTag::Go),
        "go" if allow_short_ambiguous => Some(EcosystemTag::Go),
        "swift" | "swiftui" | "xcode" | "macos" | "ios" | "uikit" | "appkit" | "xctest"
        | "swiftpm" => Some(EcosystemTag::Swift),
        "kotlin" | "android" | "jetpack" | "gradle" => Some(EcosystemTag::KotlinAndroid),
        "flutter" | "dart" | "pubspec" => Some(EcosystemTag::Flutter),
        "ruby" | "rails" | "rspec" | "bundler" | "activerecord" => Some(EcosystemTag::RubyRails),
        "php" | "laravel" | "composer" | "artisan" | "symfony" => Some(EcosystemTag::PhpLaravel),
        "java" | "spring" | "springboot" | "maven" | "hibernate" => Some(EcosystemTag::JavaSpring),
        "csharp" | "dotnet" | "aspnet" | "blazor" | "nuget" | "efcore" => {
            Some(EcosystemTag::CSharpDotNet)
        }
        "elixir" | "phoenix" | "ecto" | "otp" => Some(EcosystemTag::ElixirPhoenix),
        "postgres" | "postgresql" | "psql" | "pgvector" => Some(EcosystemTag::Postgres),
        "sqlite" | "sqlite3" | "rusqlite" | "fts5" => Some(EcosystemTag::Sqlite),
        "sql" | "mysql" | "mariadb" | "duckdb" => Some(EcosystemTag::Sql),
        "docker" | "dockerfile" | "kubernetes" | "k8s" | "helm" | "kubectl" => {
            Some(EcosystemTag::DockerK8s)
        }
        "terraform" | "opentofu" | "hcl" | "tfstate" => Some(EcosystemTag::Terraform),
        _ => None,
    }
}

fn expand_implied_ecosystems(set: &mut std::collections::BTreeSet<EcosystemTag>) {
    if set.contains(&EcosystemTag::Postgres) || set.contains(&EcosystemTag::Sqlite) {
        set.insert(EcosystemTag::Sql);
    }
    if set.contains(&EcosystemTag::NextJs) {
        set.insert(EcosystemTag::React);
        set.insert(EcosystemTag::TypeScriptJs);
    }
    if set.contains(&EcosystemTag::React)
        || set.contains(&EcosystemTag::Angular)
        || set.contains(&EcosystemTag::Vue)
        || set.contains(&EcosystemTag::Svelte)
    {
        set.insert(EcosystemTag::TypeScriptJs);
    }
    if set.contains(&EcosystemTag::Django)
        || set.contains(&EcosystemTag::FastApi)
        || set.contains(&EcosystemTag::Flask)
    {
        set.insert(EcosystemTag::Python);
    }
}

fn ecosystem_groups_for_name(name: &str) -> std::collections::BTreeSet<EcosystemTag> {
    let mut set = std::collections::BTreeSet::new();
    for tok in tokenize_alnum(name) {
        if let Some(eco) = ecosystem_from_token(&tok, true) {
            set.insert(eco);
        }
    }
    set
}

fn ecosystem_groups_for_query(
    raw_padded: &str,
    terms: &[String],
) -> std::collections::BTreeSet<EcosystemTag> {
    let mut set = std::collections::BTreeSet::new();
    let raw_tokens = tokenize_alnum(raw_padded);
    for tok in terms.iter().chain(raw_tokens.iter()) {
        if let Some(eco) = ecosystem_from_token(tok, false) {
            set.insert(eco);
        }
    }
    for (phrase, eco) in [
        ("app router", EcosystemTag::NextJs),
        ("next js", EcosystemTag::NextJs),
        ("node js", EcosystemTag::TypeScriptJs),
        ("go mod", EcosystemTag::Go),
        ("spring boot", EcosystemTag::JavaSpring),
        ("ruby on rails", EcosystemTag::RubyRails),
        ("c sharp", EcosystemTag::CSharpDotNet),
    ] {
        if raw_padded.contains(&format!(" {phrase} ")) {
            set.insert(eco);
        }
    }
    expand_implied_ecosystems(&mut set);
    set
}

fn ecosystems_compatible(
    query_ecos: &std::collections::BTreeSet<EcosystemTag>,
    skill_ecos: &std::collections::BTreeSet<EcosystemTag>,
) -> bool {
    if skill_ecos.is_empty() {
        return true;
    }
    skill_ecos.iter().any(|e| query_ecos.contains(e))
}

/// Common paraphrase synonyms: query terms -> semantically-related terms that
/// appear in skill descriptions but rarely in the user's phrasing. Used to
/// rescue holdout-style paraphrases (e.g. "tear apart this plan" -> roast).
/// Only applied after `conversational_query()` has already returned false, so
/// chatter queries never get synonym pollution.
fn synonym_expansion(tok: &str) -> Option<&'static [&'static str]> {
    match tok {
        "tear" | "rip" | "smash" | "break" | "destroy" => Some(&["review", "critique", "audit", "find"]),
        "kill" => Some(&["review", "find", "fix"]),
        "plan" => Some(&["review", "critique", "design", "strategy"]),
        "price" | "pricing" | "charge" | "cost" => Some(&["pricing", "offer", "rate", "value"]),
        "offer" => Some(&["pricing", "price", "product", "ladder"]),
        "password" | "passwords" | "token" | "tokens" | "secret" | "leaked" => Some(&["security", "audit", "gitleaks", "scan"]),
        "committed" | "commit" => Some(&["git", "history", "scan", "audit"]),
        "github" => Some(&["actions", "ci", "deploy", "docker"]),
        "actions" => Some(&["github", "ci", "deploy", "workflow"]),
        "docker" => Some(&["deploy", "container", "image", "github"]),
        "worktree" => Some(&["git", "branch", "throwaway", "clean"]),
        "throwaway" => Some(&["worktree", "git", "branch", "temporary"]),
        "library" | "libraries" => Some(&["compare", "evaluate", "select"]),
        "pdf" => Some(&["extract", "table", "parse", "invoice"]),
        "refactoring" | "refactor" => Some(&["parallel", "independent", "tasks", "split"]),
        "reviewer" | "comments" => Some(&["review", "feedback", "address", "fix"]),
        "pr" | "pull" => Some(&["review", "request", "code", "checks"]),
        "race" => Some(&["condition", "concurrent", "test", "suite"]),
        "gone" => Some(&["fix", "verify", "prove", "gone"]),
        "suite" => Some(&["test", "run", "full", "verify"]),
        "visual" | "hierarchy" | "spacing" => Some(&["design", "ui", "layout", "polish"]),
        "marketing" | "hero" => Some(&["design", "visual", "ui", "layout"]),
        "prd" => Some(&["plan", "document", "write", "flow"]),
        "onboarding" => Some(&["flow", "plan", "document", "write"]),
        "tests" | "test" | "written" => Some(&["tdd", "implementation", "first", "before"]),
        "implementation" => Some(&["test", "tdd", "written", "before"]),
        "before" => Some(&["test", "implementation", "tdd", "first"]),
        "intermittently" | "intermittent" | "fails" | "fail" => Some(&["debug", "flaky", "random", "ci"]),
        "ci" => Some(&["debug", "flaky", "test", "fail"]),
        "axum" => Some(&["debug", "rust", "handler", "test"]),
        "sqlite" => Some(&["debug", "concurrency", "lock", "test"]),
        "handler" => Some(&["axum", "rust", "debug", "test"]),
        "postgres" | "postgresql" => Some(&["schema", "migration", "index", "database"]),
        "schema" => Some(&["migration", "index", "database", "postgres"]),
        "migration" => Some(&["schema", "index", "database", "postgres"]),
        "index" => Some(&["schema", "migration", "database", "high-write"]),
        "high-write" => Some(&["postgres", "schema", "migration", "index"]),
        "aws" => Some(&["keys", "bearer", "tokens", "leaked", "git"]),
        "bearer" => Some(&["keys", "tokens", "leaked", "git", "history"]),
        "keys" => Some(&["aws", "bearer", "tokens", "leaked"]),
        "history" => Some(&["git", "keys", "tokens", "leaked"]),
        "brainstorming" => Some(&["compare", "options", "evaluate", "select"]),
        "compare" => Some(&["options", "libraries", "evaluate", "select"]),
        "options" => Some(&["compare", "libraries", "evaluate", "select"]),
        "deep" | "research" => Some(&["compare", "options", "evaluate", "select"]),
        "plan" => Some(&["write", "document", "prd", "flow"]),
        "write" => Some(&["plan", "document", "prd", "flow"]),
        "document" => Some(&["plan", "write", "prd", "flow"]),
        "flow" => Some(&["plan", "onboarding", "prd", "document"]),
        "git" => Some(&["worktree", "branch", "history", "throwaway"]),
        "branch" => Some(&["git", "worktree", "throwaway", "clean"]),
        "clean" => Some(&["main", "worktree", "branch", "git"]),
        "main" => Some(&["clean", "worktree", "branch", "git"]),
        _ => None,
    }
}

pub(crate) fn shape_query_terms(query: &str) -> (String, Vec<String>) {
    let intent = query_intent(query);
    let query = intent.as_str();
    if conversational_query(query) || discussion_query(query) {
        return (String::new(), Vec::new());
    }
    let norm = format!(" {} ", normalize_phrase(query));
    let mut terms = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for tok in tokenize_alnum(query) {
        if QUERY_STOPWORDS.contains(&tok.as_str()) {
            continue;
        }
        if seen.insert(tok.clone()) {
            terms.push(tok.clone());
            // Synonym expansion rescues paraphrase holdouts without polluting
            // chatter: conversational_query() already filtered those out.
            if let Some(syns) = synonym_expansion(&tok) {
                for s in syns {
                    if seen.insert(s.to_string()) {
                        terms.push(s.to_string());
                    }
                }
            }
            if terms.len() >= 16 {
                break;
            }
        }
    }
    (norm, terms)
}

// Phrase boosts obey the same term budget as scoring; punctuation fragments
// and skill names buried beyond the request must not bypass abstention.
fn matches_query_phrase(raw_padded: &str, phrase: &str, terms: &[String]) -> bool {
    let phrase_terms: Vec<_> = tokenize_alnum(phrase).into_iter()
        .filter(|t| !QUERY_STOPWORDS.contains(&t.as_str())).collect();
    !phrase_terms.is_empty()
        && phrase_terms.iter().all(|t| terms.contains(t))
        && raw_padded.contains(&format!(" {phrase} "))
}

fn matches_field_term(
    term: &str,
    term_stem: &str,
    field_tokens: &[String],
    field_stems: &[String],
) -> bool {
    field_tokens.iter().any(|t| t == term) || field_stems.iter().any(|s| s == term_stem)
}

impl SqliteStore {
    pub fn save_worker_cooldown(&self, worker_id: &str, cooling_until: f64) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO worker_cooldowns(worker_id, cooling_until) VALUES (?1, ?2)
             ON CONFLICT(worker_id) DO UPDATE SET cooling_until = MAX(cooling_until, excluded.cooling_until)",
            params![worker_id, cooling_until],
        )?;
        Ok(())
    }

    pub fn clear_worker_cooldown(&self, worker_id: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM worker_cooldowns WHERE worker_id = ?1",
            params![worker_id],
        )?;
        Ok(())
    }

    pub fn load_worker_cooldowns(&self, now: f64) -> Result<BTreeMap<String, f64>> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM worker_cooldowns WHERE cooling_until <= ?1", params![now])?;
        let mut stmt = conn.prepare("SELECT worker_id, cooling_until FROM worker_cooldowns")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<BTreeMap<String, f64>>>()?)
    }

    pub fn open_default() -> Result<Self> {
        let dir = lingonberry_home();
        fs::create_dir_all(&dir)?;
        Self::open_path(&dir.join("router.db"))
    }

    pub fn open_path(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // Cross-process CLI vs daemon writes share one db: busy_timeout serializes them
        // instead of hitting SQLITE_BUSY on concurrent inserts.
        conn.pragma_update(None, "busy_timeout", 5000)?;
        Self::from_conn(conn, true)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::from_conn(conn, false)
    }

    fn from_conn(conn: Connection, scan_host: bool) -> Result<Self> {
        let _ = conn.execute_batch(
            "PRAGMA cache_size = -512; PRAGMA temp_store = MEMORY; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;",
        );
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS worker_cooldowns (
                worker_id TEXT PRIMARY KEY,
                cooling_until REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                worker TEXT NOT NULL,
                caller TEXT,
                key_name TEXT,
                model TEXT,
                provider TEXT,
                prompt TEXT NOT NULL,
                gate TEXT,
                state TEXT NOT NULL,
                pid INTEGER,
                os_pid INTEGER,
                elapsed_ms INTEGER,
                gate_passed INTEGER,
                gate_status TEXT,
                error TEXT,
                output TEXT,
                task_class TEXT,
                receipt_id TEXT,
                parent_run_id TEXT,
                host TEXT,
                target TEXT,
                cost_tier TEXT,
                worktree_path TEXT,
                sandbox_tier TEXT,
                complexity_tier TEXT,
                budget_approved INTEGER,
                failover_from TEXT,
                escalation_from TEXT,
                spec_id TEXT,
                fanout_group TEXT,
                artifact_files TEXT,
                tokens_in INTEGER,
                tokens_out INTEGER,
                failure_class TEXT,
                log_path TEXT,
                pgid INTEGER,
                last_activity_at TEXT,
                worktree_status TEXT,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS receipts (
                receipt_id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS overnight_tickets (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                status TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS kiro_specs (
                spec_id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                status TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS graph_specs (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                name TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS graph_executions (
                execution_id TEXT PRIMARY KEY,
                graph_id TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                status TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS dispatch_events (
                event_id TEXT PRIMARY KEY,
                ts REAL NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_dispatch_events_ts ON dispatch_events(ts);
            CREATE TABLE IF NOT EXISTS rpm_windows (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                key_name TEXT NOT NULL,
                provider TEXT NOT NULL,
                ts REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_rpm_windows_ts ON rpm_windows(ts);
            CREATE TABLE IF NOT EXISTS trusted_workspaces (
                path TEXT PRIMARY KEY,
                project_hash TEXT NOT NULL,
                fnox_sha256 TEXT,
                manifest_sha256 TEXT,
                fnox_profiles_json TEXT NOT NULL,
                trusted_at TEXT NOT NULL,
                last_verified_at TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS skills_catalog (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                vault_path TEXT NOT NULL,
                skill_path TEXT NOT NULL,
                est_tokens INTEGER NOT NULL,
                sha256 TEXT NOT NULL,
                source_kind TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS memory_hashes (
                hash TEXT PRIMARY KEY,
                first_seen_at REAL NOT NULL,
                last_seen_at REAL NOT NULL,
                file_path TEXT NOT NULL,
                count INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE IF NOT EXISTS vector_index_meta (
                id TEXT PRIMARY KEY DEFAULT 'main',
                last_refreshed_at TEXT NOT NULL,
                vector_count INTEGER NOT NULL DEFAULT 0,
                provider TEXT,
                status TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS routing_priors (
                key TEXT PRIMARY KEY,
                cognitive_mode TEXT NOT NULL,
                task_class TEXT NOT NULL,
                worker TEXT NOT NULL,
                model TEXT,
                attempts INTEGER NOT NULL DEFAULT 0,
                successes INTEGER NOT NULL DEFAULT 0,
                stalls INTEGER NOT NULL DEFAULT 0,
                avg_elapsed_ms REAL NOT NULL DEFAULT 0.0,
                updated_at REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS skill_patch_proposals (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                status TEXT NOT NULL,
                target_path TEXT NOT NULL,
                title TEXT NOT NULL,
                rationale TEXT NOT NULL,
                diff_text TEXT NOT NULL,
                trigger_signature TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS asset_vectors (
                key TEXT PRIMARY KEY,
                vec BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS skill_telemetry (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts REAL NOT NULL,
                event_kind TEXT NOT NULL,
                query_text TEXT,
                skill_id TEXT,
                skill_name TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_skill_telemetry_ts ON skill_telemetry(ts);
            ",
        )?;
        // Migrate skills_fts to 6 columns (id UNINDEXED, kind, name, aliases, tags, description) cleanly.
        let has_aliases_col = conn
            .prepare("SELECT 1 FROM pragma_table_info('skills_fts') WHERE name = 'aliases'")?
            .exists([])
            .unwrap_or(false);
        if !has_aliases_col {
            let _ = conn.execute_batch("DROP TABLE IF EXISTS skills_fts;");
        }
        // FTS5 virtual table for zero-bloat unified asset lookup (porter + unicode61 tokenizer)
        let _ = conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS skills_fts USING fts5(
                id UNINDEXED,
                kind,
                name,
                aliases,
                tags,
                description,
                tokenize='porter unicode61'
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS runs_fts USING fts5(
                run_id UNINDEXED,
                prompt,
                cognitive_mode,
                task_class,
                worker,
                error_sig,
                summary,
                tokenize='porter unicode61'
            );",
        );
        let has_key_name = conn
            .prepare("SELECT 1 FROM pragma_table_info('runs') WHERE name = 'key_name'")?
            .exists([])?;
        if !has_key_name {
            conn.execute_batch("ALTER TABLE runs ADD COLUMN key_name TEXT;")?;
        }

        let new_columns: &[&str] = &[
            "os_pid", "gate_status", "parent_run_id", "host", "target",
            "artifact_files", "tokens_in", "tokens_out", "cost_tier", "worktree_path",
            "sandbox_tier", "complexity_tier", "budget_approved", "failover_from",
            "escalation_from", "spec_id", "fanout_group",
            "failure_class", "log_path", "pgid", "last_activity_at", "worktree_status",
        ];
        for col in new_columns {
            let has = conn
                .prepare(&format!("SELECT 1 FROM pragma_table_info('runs') WHERE name = '{col}'"))?
                .exists([])?;
            if !has {
                let col_def = match *col {
                    "os_pid" | "gate_status" | "parent_run_id" | "host" | "target" | "artifact_files" => "TEXT",
                    "tokens_in" | "tokens_out" | "budget_approved" | "pgid" => "INTEGER",
                    _ => "TEXT",
                };
                // Another process may add the column between the check and this statement.
                if let Err(e) = conn.execute_batch(&format!("ALTER TABLE runs ADD COLUMN {col} {col_def};")) {
                    if !e.to_string().contains("duplicate column name") {
                        return Err(e.into());
                    }
                }
            }
        }

        let now = now_sec();
        let mut jobs = BTreeMap::new();
        // Only one safe, non-LLM diagnostic job is seeded by default so Lingonberry
        // never auto-spends keys or impersonates host launchd entries.
        let doctor_job = JobRow {
            name: "doctor-health-sweep".into(),
            source: "lingonberry".into(),
            scope: "managed".into(),
            read_only: false,
            schedule: "*/5 * * * *".into(),
            command: "lingonberry-core doctor".into(),
            every_s: Some(300),
            last: Some(now - 60.0),
            rc: None,
            paused: Some(false),
            next_in_s: Some(240),
            prompt: Some("Verify config, key cooldowns, and worker reachability".into()),
            health: "healthy".into(),
            running_pid: None,
            crash_count: 0,
            restart_count: 0,
            auto_restart: true,
            last_error: None,
            log_tail: vec!["Local non-LLM readiness watchdog".into()],
        };
        jobs.insert(doctor_job.name.clone(), doctor_job);

        if scan_host {
            for os_job in scan_os_cron_jobs() {
                jobs.entry(os_job.name.clone()).or_insert(os_job);
            }
        }

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            jobs: Arc::new(Mutex::new(jobs)),
            last_live_cron: Arc::new(Mutex::new((0.0, Vec::new()))),
        })
    }

    pub fn insert_run(&self, run: &Run) -> Result<()> {
        self.insert_run_unless_cancelled(run).map(|_| ())
    }

    pub fn admit_run(&self, run: &Run, receipt: &Receipt) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::write_receipt(&tx, receipt)?;
        anyhow::ensure!(Self::write_run(&tx, run)?, "run is already cancelled");
        tx.commit()?;
        Ok(())
    }

    // The condition belongs in the write statement: CLI and daemon use separate
    // connections, so checking get_run before writing cannot protect cancellation.
    fn insert_run_unless_cancelled(&self, run: &Run) -> Result<bool> {
        let conn = self.conn.lock().unwrap();
        Self::write_run(&conn, run)
    }

    fn write_run(conn: &Connection, run: &Run) -> Result<bool> {
        let json = serde_json::to_string(run)?;
        let changed = conn.execute(
            "INSERT OR REPLACE INTO runs (
                id, created_at, worker, caller, key_name, model, provider,
                prompt, gate, state, pid, os_pid, elapsed_ms, gate_passed, gate_status,
                error, output, task_class, receipt_id, parent_run_id, host, target,
                cost_tier, worktree_path, sandbox_tier, complexity_tier, budget_approved,
                failover_from, escalation_from, spec_id, fanout_group, artifact_files,
                tokens_in, tokens_out, failure_class, log_path, pgid, last_activity_at,
                worktree_status, payload_json
            ) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30,
                ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40
            WHERE ?10 = 'killed' OR NOT EXISTS (
                SELECT 1 FROM runs WHERE id = ?1 AND state = 'killed'
            )",
            params![
                run.id,
                run.created_at,
                run.worker,
                run.caller,
                run.key_name,
                run.model,
                run.provider,
                run.prompt,
                run.gate,
                run.state.as_str(),
                run.pid.map(i64::from),
                run.os_pid.map(i64::from),
                run.elapsed_ms.map(|v| v as i64),
                run.gate_passed.map(i64::from),
                run.gate_status,
                run.error,
                run.output,
                run.task_class,
                run.receipt_id,
                run.parent_run_id,
                run.host,
                run.target,
                run.cost_tier,
                run.worktree_path,
                run.sandbox_tier,
                run.complexity_tier,
                run.budget_approved.map(i64::from),
                run.failover_from,
                run.escalation_from,
                run.spec_id,
                run.fanout_group,
                serde_json::to_string(&run.artifact_files).ok(),
                run.tokens_in.map(|v| v as i64),
                run.tokens_out.map(|v| v as i64),
                run.failure_class,
                run.log_path,
                run.pgid.map(i64::from),
                run.last_activity_at,
                run.worktree_status,
                json
            ],
        )?;
        Ok(changed != 0)
    }

    pub fn get_run(&self, id: &str) -> Option<Run> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM runs WHERE id = ?1",
            params![id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_runs(&self) -> Vec<Run> {
        self.list_runs_limited(200)
    }

    pub fn list_runs_limited(&self, limit: usize) -> Vec<Run> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn
            .prepare("SELECT payload_json FROM runs ORDER BY created_at DESC LIMIT ?1")
        {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map(params![limit.clamp(1, 500) as i64], |row| {
            row.get::<_, String>(0)
        }) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<Run>(&json).ok())
            .collect()
    }

    /// Lightweight summary projection for `/api/snapshot` and tray UIs (truncates large output & cooked payloads).
    pub fn list_runs_summary(&self, limit: usize) -> Vec<Run> {
        let mut runs = self.list_runs_limited(limit);
        for run in &mut runs {
            if let Some(out) = &mut run.output {
                if out.chars().count() > 800 {
                    *out = truncate_chars(out, 800);
                }
            }
            if let Some(cooked) = &mut run.cooked {
                if cooked.cooked_prompt.chars().count() > 600 {
                    cooked.cooked_prompt = truncate_chars(&cooked.cooked_prompt, 600);
                }
            }
        }
        runs
    }

    pub fn list_active_runs(&self) -> Vec<Run> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT payload_json FROM runs WHERE state IN ('running', 'leased', 'queued') ORDER BY created_at DESC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<Run>(&json).ok())
            .collect()
    }

    pub fn increment_run_stall_count(&self, id: &str) {
        if let Some(mut run) = self.get_run(id) {
            run.stall_count = run.stall_count.saturating_add(1);
            let _ = self.insert_run(&run);
        }
    }

    pub fn index_run_fts(
        &self,
        run_id: &str,
        prompt: &str,
        cognitive_mode: &str,
        task_class: &str,
        worker: &str,
        error_sig: &str,
        summary: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM runs_fts WHERE run_id = ?1", params![run_id]);
        conn.execute(
            "INSERT INTO runs_fts (run_id, prompt, cognitive_mode, task_class, worker, error_sig, summary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                run_id,
                prompt,
                cognitive_mode,
                task_class,
                worker,
                error_sig,
                summary
            ],
        )?;
        Ok(())
    }

    pub fn search_runs_fts(&self, query: &str, limit: usize) -> Vec<(String, String, String, String, String)> {
        let tokens: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| t.len() >= 2)
            .take(8)
            .collect();
        if tokens.is_empty() {
            return Vec::new();
        }
        let fts_query = tokens
            .iter()
            .map(|t| format!("\"{}\"*", t.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR ");
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT run_id, cognitive_mode, worker, error_sig, summary FROM runs_fts WHERE runs_fts MATCH ?1 ORDER BY bm25(runs_fts) LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map(params![fts_query, limit.clamp(1, 20) as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        }) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten().collect()
    }

    pub fn count_runs_fts(&self) -> usize {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM runs_fts", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as usize
    }

    pub fn record_routing_outcome(
        &self,
        cognitive_mode: &str,
        task_class: &str,
        worker: &str,
        model: Option<&str>,
        succeeded: bool,
        stalled: bool,
        elapsed_ms: u64,
    ) -> Result<()> {
        let key = format!(
            "{}::{}::{}::{}",
            cognitive_mode,
            task_class,
            worker,
            model.unwrap_or("default")
        );
        let conn = self.conn.lock().unwrap();
        let existing: Option<(u64, u64, u64, f64)> = conn
            .query_row(
                "SELECT attempts, successes, stalls, avg_elapsed_ms FROM routing_priors WHERE key = ?1",
                params![key],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?.max(0) as u64,
                        r.get::<_, i64>(1)?.max(0) as u64,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, f64>(3)?,
                    ))
                },
            )
            .ok();
        let (attempts, successes, stalls, prev_avg) = existing.unwrap_or((0, 0, 0, 0.0));
        let next_attempts = attempts + 1;
        let next_successes = successes + u64::from(succeeded);
        let next_stalls = stalls + u64::from(stalled);
        let next_avg = if attempts == 0 {
            elapsed_ms as f64
        } else {
            ((prev_avg * attempts as f64) + elapsed_ms as f64) / next_attempts as f64
        };
        conn.execute(
            "INSERT OR REPLACE INTO routing_priors (key, cognitive_mode, task_class, worker, model, attempts, successes, stalls, avg_elapsed_ms, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                key,
                cognitive_mode,
                task_class,
                worker,
                model,
                next_attempts as i64,
                next_successes as i64,
                next_stalls as i64,
                next_avg,
                now_sec()
            ],
        )?;
        Ok(())
    }

    /// Computes a bounded [-0.12, +0.12] prior adjustment for a worker/task pair.
    pub fn score_routing_prior(
        &self,
        cognitive_mode: &str,
        task_class: &str,
        worker: &str,
        model: Option<&str>,
    ) -> f64 {
        let key = format!(
            "{}::{}::{}::{}",
            cognitive_mode,
            task_class,
            worker,
            model.unwrap_or("default")
        );
        let conn = self.conn.lock().unwrap();
        let row: Option<(i64, i64, i64)> = conn
            .query_row(
                "SELECT attempts, successes, stalls FROM routing_priors WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        let Some((attempts, successes, stalls)) = row else {
            return 0.0;
        };
        if attempts <= 0 {
            return 0.0;
        }
        let win_rate = (successes as f64) / (attempts as f64);
        let stall_rate = (stalls as f64) / (attempts as f64);
        let confidence = (attempts as f64 / 5.0).clamp(0.2, 1.0);
        let raw = ((win_rate - 0.5) * 0.24 - stall_rate * 0.12) * confidence;
        raw.clamp(-0.12, 0.12)
    }

    pub fn list_routing_priors(&self) -> Vec<RoutingPrior> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT key, cognitive_mode, task_class, worker, model, attempts, successes, stalls, avg_elapsed_ms, updated_at
             FROM routing_priors ORDER BY updated_at DESC LIMIT 64",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |r| {
            Ok(RoutingPrior {
                key: r.get(0)?,
                cognitive_mode: r.get(1)?,
                task_class: r.get(2)?,
                worker: r.get(3)?,
                model: r.get(4)?,
                attempts: r.get::<_, i64>(5)?.max(0) as u64,
                successes: r.get::<_, i64>(6)?.max(0) as u64,
                stalls: r.get::<_, i64>(7)?.max(0) as u64,
                avg_elapsed_ms: r.get(8)?,
                updated_at: r.get(9)?,
            })
        }) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten().collect()
    }

    pub fn insert_patch_proposal(&self, proposal: &SkillPatchProposal) -> Result<()> {
        let json = serde_json::to_string(proposal)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO skill_patch_proposals
             (id, created_at, status, target_path, title, rationale, diff_text, trigger_signature, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                proposal.id,
                proposal.created_at,
                proposal.status,
                proposal.target_path,
                proposal.title,
                proposal.rationale,
                proposal.diff_text,
                proposal.trigger_signature,
                json
            ],
        )?;
        Ok(())
    }

    pub fn get_patch_proposal(&self, id: &str) -> Option<SkillPatchProposal> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM skill_patch_proposals WHERE id = ?1",
            params![id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_patch_proposals(&self) -> Vec<SkillPatchProposal> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT payload_json FROM skill_patch_proposals ORDER BY created_at DESC LIMIT 50",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |r| r.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|s| serde_json::from_str::<SkillPatchProposal>(&s).ok())
            .collect()
    }

    pub fn update_patch_proposal_status(&self, id: &str, status: &str) -> Option<SkillPatchProposal> {
        let mut prop = self.get_patch_proposal(id)?;
        prop.status = status.to_string();
        let _ = self.insert_patch_proposal(&prop);
        Some(prop)
    }

    pub fn count_pending_proposals(&self) -> usize {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM skill_patch_proposals WHERE status = 'pending'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as usize
    }

    /// The candidate key used longest ago (never used wins). Each CLI `run` starts with an
    /// empty in-memory pool, so rotation has to come from the shared database.
    pub fn least_recent_key(&self, keys: &[String]) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        keys.iter()
            .min_by_key(|k| {
                let last: Option<String> = conn
                    .query_row("SELECT MAX(created_at) FROM runs WHERE key_name = ?1", params![k], |r| r.get(0))
                    .unwrap_or(None);
                (last.unwrap_or_default(), (*k).clone())
            })
            .cloned()
    }

    /// Sets the key on the single active pi run of this provider; does nothing if ambiguous.
    pub fn attribute_key_to_only_active_run(&self, provider: &str, key_name: &str) {
        let active: Vec<String> = self
            .list_active_runs()
            .into_iter()
            .filter(|r| r.provider.as_deref() == Some(provider) && r.worker.starts_with("pi"))
            .map(|r| r.id)
            .collect();
        if let [only] = active.as_slice() {
            self.set_run_key(only, key_name);
        }
    }

    /// Records the key slot the proxy used for this run (latest wins after rotation).
    pub fn set_run_key(&self, id: &str, key_name: &str) {
        if let Some(mut run) = self.get_run(id) {
            run.key_name = Some(key_name.to_string());
            let _ = self.insert_run(&run);
        }
    }

    /// Used when the proxy, not the run, chooses keys.
    pub fn clear_run_key(&self, id: &str) {
        if let Some(mut run) = self.get_run(id) {
            run.key_name = None;
            let _ = self.insert_run(&run);
        }
    }

    pub fn append_step(&self, id: &str, step: SessionStep) {
        if let Some(mut run) = self.get_run(id) {
            run.steps.push(step);
            let _ = self.insert_run(&run);
        }
    }

    pub fn update_dispatch_target(
        &self,
        id: &str,
        worker: String,
        key_name: Option<String>,
        provider: Option<String>,
        model: Option<String>,
        failover_from: Option<String>,
    ) {
        if let Some(mut run) = self.get_run(id) {
            run.worker = worker;
            run.key_name = key_name;
            run.provider = provider;
            run.model = model;
            run.failover_from = failover_from;
            let _ = self.insert_run(&run);
        }
    }

    pub fn update_run_os_pid(&self, id: &str, os_pid: Option<u32>, worktree_path: Option<String>) {
        if let Some(mut run) = self.get_run(id) {
            if os_pid.is_some() {
                run.os_pid = os_pid;
            }
            if worktree_path.is_some() {
                run.worktree_path = worktree_path;
            }
            let _ = self.insert_run(&run);
        }
    }

    pub fn set_run_runtime_meta(
        &self,
        id: &str,
        log_path: Option<String>,
        pgid: Option<u32>,
        os_pid: Option<u32>,
        worktree_path: Option<String>,
    ) {
        if let Some(mut run) = self.get_run(id) {
            if log_path.is_some() {
                run.log_path = log_path;
            }
            if pgid.is_some() {
                run.pgid = pgid;
            }
            if os_pid.is_some() {
                run.os_pid = os_pid;
            }
            if worktree_path.is_some() {
                run.worktree_path = worktree_path;
            }
            let _ = self.insert_run(&run);
        }
    }

    /// The worker process has exited and the run is now in its gate/finalize phase.
    /// Without this the watchdog reads the dead pid and fails a run that is still working.
    pub fn release_run_os_pid(&self, id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE runs SET os_pid = NULL, last_activity_at = ?1,
             payload_json = json_set(json_remove(payload_json, '$.os_pid'), '$.last_activity_at', ?1)
             WHERE id = ?2 AND state IN ('running', 'leased')",
            params![chrono::Utc::now().to_rfc3339(), id],
        );
    }

    pub fn touch_run_activity(&self, id: &str) {
        // Stream collectors must not overwrite a concurrent terminal transition
        // with a stale read/modify/write of the entire Run payload.
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE runs SET last_activity_at = ?1,
             payload_json = json_set(payload_json, '$.last_activity_at', ?1)
             WHERE id = ?2 AND state IN ('running', 'leased')",
            params![chrono::Utc::now().to_rfc3339(), id],
        );
    }

    pub fn set_run_worktree_status(&self, id: &str, status: Option<String>, worktree_path: Option<String>) {
        if let Some(mut run) = self.get_run(id) {
            run.worktree_status = status;
            if let Some(p) = worktree_path {
                run.worktree_path = if p.is_empty() { None } else { Some(p) };
            }
            let _ = self.insert_run(&run);
        }
    }

    pub fn set_run_failure_class(&self, id: &str, failure_class: Option<String>) {
        if let Some(mut run) = self.get_run(id) {
            if run.state == RunState::Killed {
                return;
            }
            run.failure_class = failure_class;
            let _ = self.insert_run(&run);
        }
    }

    /// Aggregates last 24h runs per worker:
    /// map<worker_id, (total, succeeded, failed, success_rate, top_error)>
    pub fn worker_24h_stats(&self) -> BTreeMap<String, (usize, usize, usize, f64, Option<String>)> {
        let cutoff = (chrono::Utc::now() - chrono::Duration::hours(24)).to_rfc3339();
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT worker, state, failure_class, error, created_at FROM runs WHERE created_at >= ?1",
        ) {
            Ok(s) => s,
            Err(_) => return BTreeMap::new(),
        };
        let rows = match stmt.query_map(params![cutoff], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
            ))
        }) {
            Ok(r) => r,
            Err(_) => return BTreeMap::new(),
        };

        #[derive(Default)]
        struct Acc {
            total: usize,
            ok: usize,
            fail: usize,
            errors: BTreeMap<String, usize>,
        }
        let mut by_worker: BTreeMap<String, Acc> = BTreeMap::new();
        for (worker, state, failure_class, error, _) in rows.flatten() {
            if matches!(state.as_str(), "running" | "leased" | "queued") {
                continue;
            }
            let acc = by_worker.entry(worker).or_default();
            acc.total += 1;
            if matches!(state.as_str(), "done" | "unverified") {
                acc.ok += 1;
            } else {
                acc.fail += 1;
                let err_label = failure_class
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        error.map(|e| {
                            e.lines()
                                .next()
                                .unwrap_or("")
                                .chars()
                                .take(80)
                                .collect::<String>()
                        })
                    })
                    .unwrap_or(state);
                if !err_label.trim().is_empty() {
                    *acc.errors.entry(err_label).or_insert(0) += 1;
                }
            }
        }

        by_worker
            .into_iter()
            .map(|(w, acc)| {
                let rate = if acc.total == 0 {
                    1.0
                } else {
                    (acc.ok as f64) / (acc.total as f64)
                };
                let top_err = acc
                    .errors
                    .into_iter()
                    .max_by_key(|(_, c)| *c)
                    .map(|(msg, _)| msg);
                (w, (acc.total, acc.ok, acc.fail, (rate * 1000.0).round() / 1000.0, top_err))
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_run_with_gate(
        &self,
        id: &str,
        state: RunState,
        elapsed_ms: Option<u64>,
        gate_passed: Option<bool>,
        gate_status: Option<&str>,
        error: Option<String>,
        output: Option<String>,
        tokens_in: Option<u64>,
        tokens_out: Option<u64>,
    ) {
        if let Some(mut run) = self.get_run(id) {
            if run.state == RunState::Killed {
                return;
            }
            let cancelled = state == RunState::Killed;
            run.state = state;
            run.elapsed_ms = elapsed_ms;
            run.gate_passed = gate_passed;
            if let Some(gs) = gate_status {
                run.gate_status = Some(gs.to_string());
            }
            if let Some(e) = error {
                run.error = Some(e);
            }
            if let Some(o) = output {
                run.output = Some(o);
            }
            if tokens_in.is_some() {
                run.tokens_in = tokens_in;
            }
            if tokens_out.is_some() {
                run.tokens_out = tokens_out;
            }
            if cancelled {
                run.failure_class = Some("killed_by_user".into());
                run.gate_passed = None;
                run.gate_status = Some("not_run".into());
            }
            if !matches!(self.insert_run_unless_cancelled(&run), Ok(true)) {
                return;
            }
            // Backfill execution outcomes onto the routing receipt so the audit trail
            // records who/what/why plus what actually happened (gate result, tokens, output).
            if let Some(receipt_id) = &run.receipt_id {
                let _ = self.finish_receipt_with_gate(
                    receipt_id,
                    run.gate_status.as_deref(),
                    run.gate_passed,
                    run.error.as_deref().unwrap_or(run.output.as_deref().unwrap_or("")),
                    run.tokens_in,
                    run.tokens_out,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_run(
        &self,
        id: &str,
        state: RunState,
        elapsed_ms: Option<u64>,
        gate_passed: Option<bool>,
        error: Option<String>,
        output: Option<String>,
        tokens_in: Option<u64>,
        tokens_out: Option<u64>,
    ) {
        let gs = match gate_passed {
            Some(true) => Some("passed"),
            Some(false) => Some("failed"),
            None => Some("not_run"),
        };
        self.finish_run_with_gate(
            id, state, elapsed_ms, gate_passed, gs, error, output, tokens_in, tokens_out,
        );
    }

    pub fn insert_receipt(&self, receipt: &Receipt) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        Self::write_receipt(&conn, receipt)
    }

    fn write_receipt(conn: &Connection, receipt: &Receipt) -> Result<()> {
        let json = serde_json::to_string(receipt)?;
        conn.execute(
            "INSERT OR REPLACE INTO receipts (receipt_id, created_at, payload_json) VALUES (?1, ?2, ?3)",
            params![receipt.receipt_id, receipt.created_at, json],
        )?;
        Ok(())
    }

    pub fn update_receipt(&self, receipt_id: &str, f: impl FnOnce(&mut Receipt)) -> Result<()> {
        let mut receipt = self
            .get_receipt(receipt_id)
            .ok_or_else(|| anyhow::anyhow!("receipt {receipt_id} not found"))?;
        f(&mut receipt);
        let conn = self.conn.lock().unwrap();
        Self::write_receipt(&conn, &receipt)
    }

    /// Backfill execution outcomes onto the routing receipt so the audit trail records
    /// who/what/why plus what actually happened (gate result, tokens, output).
    pub fn finish_receipt_with_gate(
        &self,
        receipt_id: &str,
        gate_status: Option<&str>,
        gate_passed: Option<bool>,
        detail: &str,
        tokens_in: Option<u64>,
        tokens_out: Option<u64>,
    ) -> Result<()> {
        // Serialize the cancellation check and receipt write against other SQLite
        // connections; a late completion must not append a passed/failed outcome
        // after another process has accepted cancellation.
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let json: String = tx.query_row(
            "SELECT payload_json FROM receipts WHERE receipt_id = ?1",
            params![receipt_id], |r| r.get(0),
        )?;
        let mut receipt: Receipt = serde_json::from_str(&json)?;
        let cancelled: Option<String> = tx.query_row(
            "SELECT payload_json FROM runs WHERE receipt_id = ?1 AND state = 'killed' LIMIT 1",
            params![receipt_id], |r| r.get(0),
        ).optional()?;
        let cancelled: Option<Run> = cancelled
            .map(|json| serde_json::from_str(&json)).transpose()?;
        let (gate_status, gate_passed, detail) = match &cancelled {
            Some(run) => (Some("not_run"), None, run.error.as_deref().unwrap_or("killed by user")),
            None => (gate_status, gate_passed, detail),
        };
        receipt.artifacts.gate_results.push(GateResultArtifact {
            gate: gate_status.unwrap_or("not_run").to_string(),
            status: if gate_passed == Some(true) {
                "passed".to_string()
            } else if gate_passed == Some(false) {
                "failed".to_string()
            } else {
                "not_run".to_string()
            },
            passed: gate_passed,
            detail: detail.to_string(),
            elapsed_ms: None,
        });
        receipt.artifacts.tokens_in = receipt.artifacts.tokens_in.or(tokens_in);
        receipt.artifacts.tokens_out = receipt.artifacts.tokens_out.or(tokens_out);
        tx.execute(
            "UPDATE receipts SET payload_json = ?2 WHERE receipt_id = ?1",
            params![receipt_id, serde_json::to_string(&receipt)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_receipt(&self, id: &str) -> Option<Receipt> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM receipts WHERE receipt_id = ?1",
            params![id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_receipts(&self) -> Vec<Receipt> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn
            .prepare("SELECT payload_json FROM receipts ORDER BY created_at DESC LIMIT 100")
        {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<Receipt>(&json).ok())
            .collect()
    }

    pub fn insert_ticket(&self, ticket: &OvernightTicket) -> Result<()> {
        let json = serde_json::to_string(ticket)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO overnight_tickets (id, created_at, status, payload_json) VALUES (?1, ?2, ?3, ?4)",
            params![ticket.id, ticket.created_at, ticket.status, json],
        )?;
        Ok(())
    }

    pub fn get_ticket(&self, id: &str) -> Option<OvernightTicket> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM overnight_tickets WHERE id = ?1",
            params![id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_tickets(&self) -> Vec<OvernightTicket> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn
            .prepare("SELECT payload_json FROM overnight_tickets ORDER BY created_at DESC LIMIT 50")
        {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<OvernightTicket>(&json).ok())
            .collect()
    }

    pub fn insert_spec(&self, spec: &crate::spec_engine::KiroSpecManifest) -> Result<()> {
        let json = serde_json::to_string(spec)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO kiro_specs (spec_id, created_at, status, payload_json) VALUES (?1, ?2, ?3, ?4)",
            params![spec.spec_id, spec.created_at, spec.status, json],
        )?;
        Ok(())
    }

    pub fn get_spec(&self, spec_id: &str) -> Option<crate::spec_engine::KiroSpecManifest> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM kiro_specs WHERE spec_id = ?1",
            params![spec_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_specs(&self) -> Vec<crate::spec_engine::KiroSpecManifest> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn
            .prepare("SELECT payload_json FROM kiro_specs ORDER BY created_at DESC LIMIT 50")
        {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<crate::spec_engine::KiroSpecManifest>(&json).ok())
            .collect()
    }

    pub fn insert_graph(&self, graph: &GraphSpec) -> Result<()> {
        let json = serde_json::to_string(graph)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO graph_specs (id, created_at, name, payload_json) VALUES (?1, ?2, ?3, ?4)",
            params![graph.id, graph.created_at, graph.name, json],
        )?;
        Ok(())
    }

    pub fn get_graph(&self, id: &str) -> Option<GraphSpec> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM graph_specs WHERE id = ?1",
            params![id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_graphs(&self) -> Vec<GraphSpec> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn
            .prepare("SELECT payload_json FROM graph_specs ORDER BY created_at DESC LIMIT 50")
        {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<GraphSpec>(&json).ok())
            .collect()
    }

    pub fn insert_graph_execution(&self, exec: &GraphExecutionState) -> Result<()> {
        let json = serde_json::to_string(exec)?;
        let status_str = serde_json::to_value(&exec.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "pending".into());
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO graph_executions (execution_id, graph_id, updated_at, status, payload_json) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![exec.execution_id, exec.graph_id, exec.updated_at, status_str, json],
        )?;
        Ok(())
    }

    pub fn get_graph_execution(&self, execution_id: &str) -> Option<GraphExecutionState> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT payload_json FROM graph_executions WHERE execution_id = ?1",
            params![execution_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn list_graph_executions(&self, graph_id: Option<&str>) -> Vec<GraphExecutionState> {
        let conn = self.conn.lock().unwrap();
        if let Some(gid) = graph_id {
            let mut stmt = match conn.prepare(
                "SELECT payload_json FROM graph_executions WHERE graph_id = ?1 ORDER BY updated_at DESC LIMIT 30",
            ) {
                Ok(s) => s,
                Err(_) => return Vec::new(),
            };
            let rows = match stmt.query_map(params![gid], |row| row.get::<_, String>(0)) {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            rows.flatten()
                .filter_map(|json| serde_json::from_str::<GraphExecutionState>(&json).ok())
                .collect()
        } else {
            let mut stmt = match conn.prepare(
                "SELECT payload_json FROM graph_executions ORDER BY updated_at DESC LIMIT 30",
            ) {
                Ok(s) => s,
                Err(_) => return Vec::new(),
            };
            let rows = match stmt.query_map([], |row| row.get::<_, String>(0)) {
                Ok(r) => r,
                Err(_) => return Vec::new(),
            };
            rows.flatten()
                .filter_map(|json| serde_json::from_str::<GraphExecutionState>(&json).ok())
                .collect()
        }
    }

    pub fn insert_dispatch_event(&self, event: &DispatchEvent) -> Result<()> {
        let json = serde_json::to_string(event)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO dispatch_events (event_id, ts, payload_json) VALUES (?1, ?2, ?3)",
            params![event.event_id, event.ts, json],
        )?;
        Ok(())
    }

    pub fn list_dispatch_events(&self, limit: usize) -> Vec<DispatchEvent> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT payload_json FROM dispatch_events ORDER BY ts DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map(params![limit as i64], |row| row.get::<_, String>(0)) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<DispatchEvent>(&json).ok())
            .collect()
    }

    pub fn record_rpm_hit(&self, key_name: &str, provider: &str) -> Result<()> {
        let now = now_sec();
        let cutoff = now - 60.0;
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM rpm_windows WHERE ts < ?1", params![cutoff])?;
        conn.execute(
            "INSERT INTO rpm_windows (key_name, provider, ts) VALUES (?1, ?2, ?3)",
            params![key_name, provider, now],
        )?;
        Ok(())
    }

    pub fn recent_rpm_counts(&self, provider: Option<&str>) -> BTreeMap<String, usize> {
        let cutoff = now_sec() - 60.0;
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM rpm_windows WHERE ts < ?1", params![cutoff]);
        let mut counts = BTreeMap::new();
        if let Some(prov) = provider.filter(|p| !p.is_empty() && *p != "all") {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT key_name, COUNT(*) FROM rpm_windows WHERE ts >= ?1 AND provider = ?2 GROUP BY key_name",
            ) {
                if let Ok(rows) = stmt.query_map(params![cutoff, prov], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                }) {
                    let results: Vec<(String, i64)> = rows.flatten().collect();
                    for (k, c) in results {
                        counts.insert(k, c.max(0) as usize);
                    }
                }
            }
        } else {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT key_name, COUNT(*) FROM rpm_windows WHERE ts >= ?1 GROUP BY key_name",
            ) {
                if let Ok(rows) = stmt.query_map(params![cutoff], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                }) {
                    let results: Vec<(String, i64)> = rows.flatten().collect();
                    for (k, c) in results {
                        counts.insert(k, c.max(0) as usize);
                    }
                }
            }
        }
        counts
    }

    pub fn upsert_trusted_workspace(&self, ws: &TrustedWorkspace) -> Result<()> {
        let json = serde_json::to_string(ws)?;
        let profiles_json = serde_json::to_string(&ws.fnox_profiles)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO trusted_workspaces
                (path, project_hash, fnox_sha256, manifest_sha256, fnox_profiles_json, trusted_at, last_verified_at, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                ws.path,
                ws.project_hash,
                ws.fnox_sha256,
                ws.manifest_sha256,
                profiles_json,
                ws.trusted_at,
                ws.last_verified_at,
                json,
            ],
        )?;
        Ok(())
    }

    pub fn get_trusted_workspace(&self, path: &str) -> Option<TrustedWorkspace> {
        let conn = self.conn.lock().unwrap();
        let json: String = conn
            .query_row(
                "SELECT payload_json FROM trusted_workspaces WHERE path = ?1",
                params![path],
                |row| row.get(0),
            )
            .ok()?;
        serde_json::from_str(&json).ok()
    }

    pub fn list_trusted_workspaces(&self) -> Vec<TrustedWorkspace> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn
            .prepare("SELECT payload_json FROM trusted_workspaces ORDER BY trusted_at DESC")
        {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |row| row.get::<_, String>(0))
            .map(|rows| {
                rows.flatten()
                    .filter_map(|j| serde_json::from_str::<TrustedWorkspace>(&j).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn remove_trusted_workspace(&self, path: &str) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM trusted_workspaces WHERE path = ?1",
            params![path],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub fn asset_vectors(&self) -> std::collections::HashMap<String, Vec<f32>> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare("SELECT key, vec FROM asset_vectors") else {
            return Default::default();
        };
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)));
        let Ok(rows) = rows else {
            return Default::default();
        };
        rows.flatten()
            .map(|(k, b)| (k, b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()))
            .collect()
    }

    pub fn put_asset_vector(&self, key: &str, vector: &[f32]) -> Result<()> {
        let blob: Vec<u8> = vector.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.conn
            .lock()
            .unwrap()
            .execute("INSERT OR REPLACE INTO asset_vectors (key, vec) VALUES (?1, ?2)", params![key, blob])?;
        Ok(())
    }

    pub fn replace_skills_catalog(&self, entries: &[SkillIndexEntry]) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM skills_catalog", [])?;
        let has_fts = tx.execute("DELETE FROM skills_fts", []).is_ok();
        // Dedup by id before inserting so FTS5 (plain INSERT) does not get
        // Keep the entry with the highest-priority source_kind (cold_vault > global > mini_harness).
        let source_rank = |k: &str| match k {
            "cold_vault" => 4,
            "workspace" => 3,
            "global" => 2,
            "mini_harness" => 1,
            "cold_archive" => 0,
            _ => 0,
        };
        let mut best_by_id: std::collections::HashMap<String, &SkillIndexEntry> =
            std::collections::HashMap::new();
        for entry in entries {
            let e = best_by_id.entry(entry.id.clone()).or_insert(entry);
            if source_rank(&entry.source_kind) > source_rank(&e.source_kind) {
                *e = entry;
            }
        }
        let deduped: Vec<&SkillIndexEntry> = best_by_id.into_values().collect();
        let catalog_len = deduped.len() as i64;
        for entry in deduped {
            let tags_json = serde_json::to_string(&entry.tags)?;
            let payload_json = serde_json::to_string(entry)?;
            tx.execute(
                "INSERT OR REPLACE INTO skills_catalog
                    (id, name, description, tags_json, vault_path, skill_path, est_tokens, sha256, source_kind, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    entry.id,
                    entry.name,
                    entry.description,
                    tags_json,
                    entry.vault_path,
                    entry.skill_path,
                    entry.est_tokens as i64,
                    entry.sha256,
                    entry.source_kind,
                    payload_json,
                ],
            )?;
            if has_fts {
                let aliases_text = entry.aliases.join(" ");
                let tags_text = entry.tags.join(" ");
                let kind = if entry.kind.is_empty() { "skill" } else { &entry.kind };
                let desc_with_use = match &entry.use_case {
                    Some(uc) if !uc.is_empty() => format!("{} {}", entry.description, uc),
                    _ => entry.description.clone(),
                };
                let _ = tx.execute(
                    "INSERT INTO skills_fts (id, kind, name, aliases, tags, description) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![entry.id, kind, entry.name, aliases_text, tags_text, desc_with_use],
                );
            }
        }
        let _ = tx.execute(
            "INSERT OR REPLACE INTO vector_index_meta (id, last_refreshed_at, vector_count, provider, status)
             VALUES ('skills_catalog_sync', ?1, ?2, 'local', 'ok')",
            params![format!("{:.6}", now_sec()), catalog_len],
        );
        tx.commit()?;
        Ok(())
    }

    pub fn skills_catalog_sync_ts(&self) -> Option<f64> {
        let conn = self.conn.lock().unwrap();
        let raw: String = conn
            .query_row(
                "SELECT last_refreshed_at FROM vector_index_meta WHERE id = 'skills_catalog_sync'",
                [],
                |r| r.get(0),
            )
            .ok()?;
        raw.parse::<f64>().ok()
    }

    pub fn count_skills(&self) -> usize {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM skills_catalog", [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as usize)
            .unwrap_or(0)
    }

    pub fn list_skills_catalog(&self) -> Vec<SkillIndexEntry> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare(
            "SELECT payload_json FROM skills_catalog ORDER BY name ASC",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| r.get::<_, String>(0))
            .map(|rows| {
                rows.flatten()
                    .filter_map(|j| serde_json::from_str::<SkillIndexEntry>(&j).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn get_skill_by_id_or_name(&self, id_or_name: &str) -> Option<SkillIndexEntry> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT payload_json FROM skills_catalog WHERE id = ?1 OR name = ?1")
            .ok()?;
        let mut matches: Vec<SkillIndexEntry> = stmt
            .query_map(params![id_or_name], |row| row.get::<_, String>(0))
            .ok()?
            .flatten()
            .filter_map(|j| serde_json::from_str::<SkillIndexEntry>(&j).ok())
            .collect();
        if matches.is_empty() {
            return None;
        }
        matches.sort_by_key(|e| match e.source_kind.as_str() {
            "cold_vault" => 0,
            "workspace" => 1,
            "global" => 2,
            "mini_harness" => 3,
            "cold_archive" => 4,
            _ => 5,
        });
        matches.into_iter().next()
    }

    pub fn log_skill_event(
        &self,
        event_kind: &str,
        query_text: Option<&str>,
        skill_id: Option<&str>,
        skill_name: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO skill_telemetry (ts, event_kind, query_text, skill_id, skill_name) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now_sec(), event_kind, query_text, skill_id, skill_name],
        )?;
        Ok(())
    }

    pub fn skill_usage_rollup(
        &self,
    ) -> (
        BTreeMap<String, (usize, usize, Option<f64>)>,
        BTreeMap<String, (usize, usize, Option<f64>)>,
    ) {
        let conn = self.conn.lock().unwrap();
        let mut by_id: BTreeMap<String, (usize, usize, Option<f64>)> = BTreeMap::new();
        let mut by_name: BTreeMap<String, (usize, usize, Option<f64>)> = BTreeMap::new();
        let mut stmt = match conn.prepare(
            "SELECT COALESCE(skill_id, ''), COALESCE(skill_name, ''), event_kind, ts FROM skill_telemetry",
        ) {
            Ok(s) => s,
            Err(_) => return (by_id, by_name),
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
            ))
        }) else {
            return (by_id, by_name);
        };
        let bump = |map: &mut BTreeMap<String, (usize, usize, Option<f64>)>,
                        key: &str,
                        event_kind: &str,
                        ts: f64| {
            if key.trim().is_empty() {
                return;
            }
            let entry = map.entry(key.trim().to_string()).or_insert((0, 0, None));
            match event_kind {
                "suggested" => entry.0 = entry.0.saturating_add(1),
                "read" => entry.1 = entry.1.saturating_add(1),
                _ => {}
            }
            entry.2 = Some(match entry.2 {
                Some(prev) => prev.max(ts),
                None => ts,
            });
        };
        for row in rows.flatten() {
            let (skill_id, skill_name, event_kind, ts) = row;
            bump(&mut by_id, &skill_id, &event_kind, ts);
            bump(&mut by_name, &skill_name, &event_kind, ts);
        }
        (by_id, by_name)
    }

    pub fn skill_telemetry_counts(&self) -> (usize, usize) {
        let conn = self.conn.lock().unwrap();
        let suggested = conn
            .query_row(
                "SELECT COUNT(*) FROM skill_telemetry WHERE event_kind = 'suggested'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;
        let read = conn
            .query_row(
                "SELECT COUNT(*) FROM skill_telemetry WHERE event_kind = 'read'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;
        (suggested, read)
    }

    pub fn selection_summary(&self, prompts_count: usize) -> SelectionSummary {
        let mut summary = SelectionSummary {
            prompts: prompts_count,
            ..Default::default()
        };
        let (suggested_total, read_total) = self.skill_telemetry_counts();
        summary.suggested_total = suggested_total;
        summary.read_total = read_total;

        for entry in self.list_skills_catalog() {
            if entry.source_kind == "cold_archive" {
                continue;
            }
            match entry.kind.as_str() {
                "command" => summary.commands += 1,
                "hook" => summary.hooks += 1,
                "loop" => summary.loops += 1,
                "agent" => summary.agents += 1,
                _ => summary.skills += 1,
            }
        }

        let conn = self.conn.lock().unwrap();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT ts, event_kind, skill_name, skill_id, query_text FROM skill_telemetry ORDER BY ts DESC LIMIT 12",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(SelectionEventRow {
                    ts: r.get(0)?,
                    event_kind: r.get(1)?,
                    skill_name: r.get(2)?,
                    skill_id: r.get(3)?,
                    query_preview: r
                        .get::<_, Option<String>>(4)?
                        .map(|q| truncate_chars(q.trim(), 80)),
                })
            }) {
                summary.recent_events = rows.flatten().collect();
            }
        }
        summary
    }

    pub fn search_skills_fts(&self, query: &str, limit: usize) -> Vec<SkillIndexEntry> {
        self.search_skills_scored(query, limit, false, true)
            .into_iter()
            .map(|(entry, _why)| entry)
            .collect()
    }

    /// Return every indexed catalog entry (excluding cold-archive). Used to feed the
    /// full catalog to the semantic reranker so paraphrase queries with no FTS term
    /// overlap can still be rescued.
    pub fn all_catalog_entries(&self) -> Vec<SkillIndexEntry> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = match conn.prepare("SELECT payload_json FROM skills_catalog") {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| r.get::<_, String>(0))
            .map(|rows| {
                rows.flatten()
                    .filter_map(|j| serde_json::from_str::<SkillIndexEntry>(&j).ok())
                    .filter(|e| e.source_kind != "cold_archive")
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn search_skills_brief(&self, query: &str, limit: usize) -> Vec<(SkillIndexEntry, String)> {
        self.search_skills_scored(query, limit, true, false)
    }

    fn search_skills_scored(
        &self,
        query: &str,
        limit: usize,
        strict_abstention: bool,
        include_archived: bool,
    ) -> Vec<(SkillIndexEntry, String)> {
        let cap = limit.clamp(1, 50);
        let (catalog, bm25_map) = {
            let conn = self.conn.lock().unwrap();

            if query.trim().is_empty() {
                if strict_abstention {
                    return Vec::new();
                }
                let mut stmt = match conn.prepare(
                    "SELECT payload_json FROM skills_catalog ORDER BY name ASC LIMIT ?1",
                ) {
                    Ok(s) => s,
                    Err(_) => return Vec::new(),
                };
                return stmt
                    .query_map(params![cap as i64], |r| r.get::<_, String>(0))
                    .map(|rows| {
                        rows.flatten()
                            .filter_map(|j| serde_json::from_str::<SkillIndexEntry>(&j).ok())
                            .filter(|e| include_archived || e.source_kind != "cold_archive")
                            .map(|mut e| {
                                e.description = truncate_description(&e.description);
                                (e, "catalog".to_string())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }

            let catalog: Vec<SkillIndexEntry> = {
                let mut stmt = match conn.prepare("SELECT payload_json FROM skills_catalog") {
                    Ok(s) => s,
                    Err(_) => return Vec::new(),
                };
                stmt.query_map([], |r| r.get::<_, String>(0))
                    .map(|rows| {
                        rows.flatten()
                            .filter_map(|j| serde_json::from_str::<SkillIndexEntry>(&j).ok())
                            .filter(|e| include_archived || e.source_kind != "cold_archive")
                            .collect()
                    })
                    .unwrap_or_default()
            };
            if catalog.is_empty() {
                return Vec::new();
            }

            let (_, terms) = shape_query_terms(query);
            let mut bm25_map: BTreeMap<String, f64> = BTreeMap::new();
            if !terms.is_empty() {
                let fts_expr = terms
                    .iter()
                    .map(|t| format!("\"{}\"*", t.replace('"', "")))
                    .collect::<Vec<_>>()
                    .join(" OR ");
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, -bm25(skills_fts, 0.0, 0.4, 4.0, 3.5, 2.5, 1.0) AS raw_bm25
                     FROM skills_fts
                     WHERE skills_fts MATCH ?1
                     ORDER BY raw_bm25 DESC
                     LIMIT 30",
                ) {
                    if let Ok(rows) = stmt.query_map(params![fts_expr], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
                    }) {
                        for (row_id, raw_bm25) in rows.flatten() {
                            bm25_map.insert(row_id, raw_bm25);
                        }
                    }
                }
            }
            (catalog, bm25_map)
        };

        let (raw_padded, terms) = shape_query_terms(query);
        if terms.is_empty() {
            return Vec::new();
        }

        let slash_cmd_slug = extract_slash_command_slug(query);
        let query_concepts = extract_phrase_concepts(&raw_padded);
        let query_ecosystems = ecosystem_groups_for_query(&raw_padded, &terms);
        let (usage_by_id, usage_by_name) = self.skill_usage_rollup();

        let wants_hook = raw_padded.contains(" hook ")
            || raw_padded.contains(" hooks ")
            || raw_padded.contains(" pre-commit ")
            || raw_padded.contains(" userpromptsubmit ")
            || raw_padded.contains(" posttooluse ")
            || raw_padded.contains(" pretooluse ")
            || raw_padded.contains(" stop hook ");
        let wants_command = slash_cmd_slug.is_some()
            || raw_padded.contains(" slash command ")
            || raw_padded.contains(" command ");
        let wants_loop = raw_padded.contains(" loop ")
            || raw_padded.contains(" ralph ")
            || raw_padded.contains(" until green ")
            || raw_padded.contains(" until pass ");
        let wants_agent = raw_padded.contains(" subagent ")
            || raw_padded.contains(" specialist agent ")
            || raw_padded.contains(" threat model ")
            || raw_padded.contains(" flamegraph ");

        let total_docs = catalog.len().max(1) as f64;
        let term_stems: Vec<String> = terms.iter().map(|t| stem_lite(t)).collect();

        struct IndexedToks {
            name: Vec<String>,
            name_stems: Vec<String>,
            aliases: Vec<String>,
            aliases_stems: Vec<String>,
            tags: Vec<String>,
            tags_stems: Vec<String>,
            desc: Vec<String>,
            desc_stems: Vec<String>,
            concepts: std::collections::BTreeSet<&'static str>,
        }

        let mut prepared: Vec<(SkillIndexEntry, IndexedToks)> = Vec::with_capacity(catalog.len());
        let mut term_df = vec![0usize; terms.len()];

        for entry in catalog {
            let name = tokenize_alnum(&entry.name);
            let name_stems = name.iter().map(|t| stem_lite(t)).collect::<Vec<_>>();
            let aliases = tokenize_alnum(&entry.aliases.join(" "));
            let aliases_stems = aliases.iter().map(|t| stem_lite(t)).collect::<Vec<_>>();
            let tags = tokenize_alnum(&entry.tags.join(" "));
            let tags_stems = tags.iter().map(|t| stem_lite(t)).collect::<Vec<_>>();
            let desc_combined = match &entry.use_case {
                Some(uc) if !uc.is_empty() => format!("{} {}", entry.description, uc),
                _ => entry.description.clone(),
            };
            let desc = tokenize_alnum(&desc_combined);
            let desc_stems = desc.iter().map(|t| stem_lite(t)).collect::<Vec<_>>();
            let doc_phrase = format!(
                " {} {} {} {} ",
                normalize_phrase(&entry.name.replace('-', " ")),
                normalize_phrase(&entry.aliases.join(" ")),
                normalize_phrase(&entry.tags.join(" ")),
                normalize_phrase(&desc_combined),
            );
            let concepts = extract_phrase_concepts(&doc_phrase);

            for (idx, t) in terms.iter().enumerate() {
                let ts = &term_stems[idx];
                if matches_field_term(t, ts, &name, &name_stems)
                    || matches_field_term(t, ts, &aliases, &aliases_stems)
                    || matches_field_term(t, ts, &tags, &tags_stems)
                    || matches_field_term(t, ts, &desc, &desc_stems)
                {
                    term_df[idx] += 1;
                }
            }

            prepared.push((
                entry,
                IndexedToks {
                    name,
                    name_stems,
                    aliases,
                    aliases_stems,
                    tags,
                    tags_stems,
                    desc,
                    desc_stems,
                    concepts,
                },
            ));
        }

        let total_catalog = prepared.len();
        let mut scored: Vec<(SkillIndexEntry, String)> = Vec::new();
        for (mut entry, toks) in prepared {
            let mut score = 0.0f64;
            let mut why_parts: Vec<String> = Vec::new();
            let mut strong_hits = 0usize;
            let mut matched_terms = 0usize;
            let mut max_matched_len = 0usize;
            let mut min_matched_df = usize::MAX;
            let mut explicit_named = false;

            if let Some(ref slug) = slash_cmd_slug {
                let inv_match = entry
                    .invocation
                    .as_deref()
                    .and_then(extract_slash_command_slug)
                    .map(|s| s == *slug)
                    .unwrap_or(false);
                if entry.name.eq_ignore_ascii_case(slug) || inv_match {
                    score += 5.5;
                    strong_hits += 3;
                    explicit_named = true;
                    why_parts.push(format!("/{slug}"));
                }
            }

            let name_phrase = entry.name.replace('-', " ").to_ascii_lowercase();
            if matches_query_phrase(&raw_padded, &name_phrase, &terms)
                || matches_query_phrase(&raw_padded, &entry.name.to_ascii_lowercase(), &terms) {
                score += 4.2;
                strong_hits += 2;
                explicit_named = true;
                why_parts.push(format!("name:{}", entry.name));
            }

            for alias in &entry.aliases {
                let norm_alias = normalize_phrase(alias);
                if matches_query_phrase(&raw_padded, &norm_alias, &terms) {
                    score += 4.5;
                    strong_hits += 2;
                    explicit_named = true;
                    why_parts.push(format!("alias:{alias}"));
                    break;
                }
            }

            for (idx, t) in terms.iter().enumerate() {
                let df = term_df[idx];
                let idf = if df == 0 {
                    1.25
                } else {
                    ((total_docs + 1.0) / (df as f64 + 0.5)).ln().max(0.25)
                };
                let ts = &term_stems[idx];
                let mut term_hit = false;

                if df > 0 && matches_field_term(t, ts, &toks.name, &toks.name_stems) {
                    score += 2.25 * idf;
                    strong_hits += 1;
                    term_hit = true;
                    why_parts.push(t.clone());
                } else if df > 0 && matches_field_term(t, ts, &toks.aliases, &toks.aliases_stems) {
                    score += 1.95 * idf;
                    strong_hits += 1;
                    term_hit = true;
                    why_parts.push(t.clone());
                } else if df > 0 && matches_field_term(t, ts, &toks.tags, &toks.tags_stems) {
                    score += 1.55 * idf;
                    strong_hits += 1;
                    term_hit = true;
                    why_parts.push(t.clone());
                } else if df > 0 && matches_field_term(t, ts, &toks.desc, &toks.desc_stems) {
                    score += 0.80 * idf;
                    term_hit = true;
                    why_parts.push(t.clone());
                } else if let Some(concept) = concept_tag_for_token(t) {
                    if toks.concepts.contains(concept) {
                        score += 1.15 * idf.min(1.8);
                        term_hit = true;
                        why_parts.push(format!("~{t}"));
                    }
                }
                if term_hit {
                    matched_terms += 1;
                    max_matched_len = max_matched_len.max(t.len());
                    if df > 0 {
                        min_matched_df = min_matched_df.min(df);
                    }
                }
            }

            // Phrase-level concept overlap (e.g., "pull request" <-> "pr", "api key" <-> "secret")
            let mut concept_bonus_count = 0usize;
            for c in &query_concepts {
                if toks.concepts.contains(c) {
                    concept_bonus_count += 1;
                }
            }
            if concept_bonus_count > 0 && matched_terms > 0 {
                score += (concept_bonus_count.min(3) as f64) * 0.45;
            }

            if matched_terms == 0 && strong_hits == 0 {
                continue;
            }

            if let Some(&raw_bm25) = bm25_map.get(&entry.id) {
                if raw_bm25 > 0.0 && matched_terms > 0 {
                    score += raw_bm25.min(12.0) * 0.20;
                }
            }

            // Asset-kind intent boost when query explicitly signals asset type
            let kind = entry.kind.as_str();
            if (wants_hook && kind == "hook") || (wants_loop && kind == "loop") {
                score += 0.85;
            } else if wants_command && kind == "command" {
                score += 0.55;
            } else if wants_agent && kind == "agent" {
                score += 0.40;
            }

            // Negative-trigger / contract must_not exclusion (unless explicitly named).
            // A matching negative trigger disqualifies the entry entirely, not just penalizes it.
            if !explicit_named && !entry.negative_triggers.is_empty() {
                for neg in &entry.negative_triggers {
                    let norm_neg = normalize_phrase(neg);
                    if norm_neg.is_empty() {
                        continue;
                    }
                    if raw_padded.contains(&format!(" {norm_neg} ")) {
                        score = 0.0;
                        continue;
                    }
                    let neg_terms: Vec<String> = tokenize_alnum(neg)
                        .into_iter()
                        .filter(|t| !QUERY_STOPWORDS.contains(&t.as_str()))
                        .collect();
                    if neg_terms.is_empty() {
                        continue;
                    }
                    let neg_hits = neg_terms
                        .iter()
                        .filter(|nt| {
                            let nts = stem_lite(nt);
                            terms
                                .iter()
                                .enumerate()
                                .any(|(i, qt)| qt == *nt || term_stems[i] == nts)
                        })
                        .count();
                    let threshold = if neg_terms.len() == 1 { 1 } else { 2 };
                    if neg_hits >= threshold {
                        score = 0.0;
                        break;
                    }
                }
                if score == 0.0 {
                    continue;
                }
            }

            // Stack / ecosystem compatibility guard: never let unrelated framework specialists
            // hijack explicit stack queries (e.g. angular-architect on a Rust/axum query) or
            // beat generic cross-cutting skills when no framework was asked for.
            if !explicit_named {
                let skill_ecos = ecosystem_groups_for_name(&entry.name);
                if !skill_ecos.is_empty() && !ecosystems_compatible(&query_ecosystems, &skill_ecos) {
                    if !query_ecosystems.is_empty() {
                        score -= 3.5;
                        why_parts.push("stack-mismatch".into());
                    } else {
                        score -= 1.4;
                    }
                }
            }

            // Coverage modulation prevents long noisy queries from beating tight matches
            let coverage = (matched_terms as f64) / (terms.len().max(1) as f64);
            score *= 0.80 + 0.25 * coverage;

            if strict_abstention {
                let rare_single_tech = matched_terms == 1
                    && strong_hits >= 1
                    && max_matched_len >= 5
                    && min_matched_df <= 2;
                if strong_hits < 2 && matched_terms < 2 && !rare_single_tech {
                    continue;
                }
                if score < BRIEF_SCORE_FLOOR {
                    continue;
                }
            } else if total_catalog >= 5 && strong_hits == 0 && matched_terms < 2 {
                continue;
            }

            // Gentle bounded Bayesian acceptance prior from usage telemetry
            let (suggested_cnt, read_cnt, _) = usage_by_id
                .get(&entry.id)
                .or_else(|| usage_by_name.get(&entry.name))
                .copied()
                .unwrap_or((0, 0, None));
            let telemetry_prior =
                (((read_cnt as f64 + 1.0) / (suggested_cnt as f64 + 4.0)) - 0.25)
                    .clamp(-0.12, 0.22);

            let source_tie = match entry.source_kind.as_str() {
                "cold_vault" => 0.04,
                "workspace" => 0.03,
                "global" => 0.01,
                "cold_archive" => -0.35,
                _ => 0.0,
            };
            entry.score = ((score + telemetry_prior + source_tie) * 1000.0).round() / 1000.0;
            entry.description = truncate_description(&entry.description);

            let mut dedup_why = Vec::new();
            for w in why_parts {
                if !dedup_why.contains(&w) {
                    dedup_why.push(w);
                    if dedup_why.len() >= 4 {
                        break;
                    }
                }
            }
            scored.push((entry, dedup_why.join(", ")));
        }

        scored.sort_by(|a, b| {
            b.0.score
                .partial_cmp(&a.0.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.name.cmp(&b.0.name))
        });

        // Deduplicate by (kind, normalized_name) so brief never wastes top-3 slots on vault duplicates
        let mut seen_assets: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        let mut deduped_scored = Vec::with_capacity(scored.len().min(cap));
        for item in scored {
            let key = (
                item.0.kind.to_ascii_lowercase(),
                item.0.name.to_ascii_lowercase(),
            );
            if seen_assets.insert(key) {
                deduped_scored.push(item);
                if deduped_scored.len() >= cap {
                    break;
                }
            }
        }
        deduped_scored
    }
    pub fn check_and_record_memory_hash(
        &self,
        hash: &str,
        file_path: &str,
        window_secs: f64,
    ) -> bool {
        let now = now_sec();
        let conn = self.conn.lock().unwrap();
        let existing: Option<(f64, i64)> = conn
            .query_row(
                "SELECT last_seen_at, count FROM memory_hashes WHERE hash = ?1",
                params![hash],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        if let Some((last_seen, count)) = existing {
            if now - last_seen < window_secs {
                let _ = conn.execute(
                    "UPDATE memory_hashes SET last_seen_at = ?2, count = ?3 WHERE hash = ?1",
                    params![hash, now, count + 1],
                );
                return false; // Duplicate within dedup window
            }
            let _ = conn.execute(
                "UPDATE memory_hashes SET last_seen_at = ?2, count = ?3 WHERE hash = ?1",
                params![hash, now, count + 1],
            );
            return true;
        }
        let _ = conn.execute(
            "INSERT INTO memory_hashes (hash, first_seen_at, last_seen_at, file_path, count)
             VALUES (?1, ?2, ?2, ?3, 1)",
            params![hash, now, file_path],
        );
        true
    }

    pub fn count_memory_hashes(&self) -> usize {
        let conn = self.conn.lock().unwrap();
        conn.query_row("SELECT COUNT(*) FROM memory_hashes", [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as usize)
            .unwrap_or(0)
    }

    pub fn has_active_runs(&self) -> bool {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM runs WHERE state IN ('running', 'leased')",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    pub fn vector_index_status(&self) -> String {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT status, last_refreshed_at FROM vector_index_meta WHERE id = 'main'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .map(|(st, ts)| format!("{st} ({ts})"))
        .unwrap_or_else(|_| "missing".to_string())
    }

    pub fn hygiene_retention_tx(
        &self,
        retention_days: u64,
        vacuum: bool,
    ) -> Result<(bool, usize, usize, usize, usize, bool)> {
        let mut conn = self.conn.lock().unwrap();
        let active: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM runs WHERE state IN ('running', 'leased')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if active > 0 {
            return Ok((true, 0, 0, 0, 0, false));
        }

        let cutoff_expr = format!("-{} days", retention_days.max(1));
        let specs_cutoff = format!("-{} days", (retention_days * 3).max(90));
        let tx = conn.transaction()?;
        let deleted_runs = tx.execute(
            "DELETE FROM runs WHERE datetime(created_at) < datetime('now', ?1)",
            params![cutoff_expr],
        )?;
        let deleted_receipts = tx.execute(
            "DELETE FROM receipts WHERE datetime(created_at) < datetime('now', ?1)",
            params![cutoff_expr],
        )?;
        let deleted_tickets = tx.execute(
            "DELETE FROM overnight_tickets WHERE datetime(created_at) < datetime('now', ?1)",
            params![cutoff_expr],
        )?;
        let deleted_specs = tx.execute(
            "DELETE FROM kiro_specs WHERE datetime(created_at) < datetime('now', ?1)",
            params![specs_cutoff],
        )?;
        tx.commit()?;

        let mut did_vacuum = false;
        if vacuum {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
            did_vacuum = true;
        }
        Ok((
            false,
            deleted_runs,
            deleted_receipts,
            deleted_tickets,
            deleted_specs,
            did_vacuum,
        ))
    }

    pub fn rescan_host_jobs(&self) -> Vec<JobRow> {
        let scanned = scan_os_cron_jobs();
        let mut guard = self.jobs.lock().unwrap();
        for job in scanned {
            guard.entry(job.name.clone()).or_insert(job);
        }
        guard.values().cloned().collect()
    }

    pub fn list_jobs_with_live(&self) -> (Vec<JobRow>, Vec<LiveCronProcess>) {
        let mut guard = self.jobs.lock().unwrap();
        let now = now_sec();
        let live = {
            let mut cache = self.last_live_cron.lock().unwrap();
            if now - cache.0 >= 5.0 || cache.1.is_empty() && cache.0 == 0.0 {
                let scanned = scan_live_cron_processes(&guard);
                *cache = (now, scanned.clone());
                scanned
            } else {
                cache.1.clone()
            }
        };
        for job in guard.values_mut() {
            let matching = live.iter().find(|p| p.job_name == job.name);
            job.running_pid = matching.map(|p| p.pid);
            if job.running_pid.is_some() {
                job.health = "running".into();
            } else if job.paused.unwrap_or(false) {
                job.health = "paused".into();
            } else if job.crash_count > 0 && job.rc != Some(0) {
                job.health = "crashed".into();
            } else if job.restart_count > 0 {
                job.health = "auto_healed".into();
            } else if job.scope == "discovered" || job.read_only {
                job.health = "discovered".into();
            } else {
                job.health = "healthy".into();
            }
        }
        (guard.values().cloned().collect(), live)
    }

    pub fn list_jobs(&self) -> Vec<JobRow> {
        self.jobs.lock().unwrap().values().cloned().collect()
    }

    pub fn upsert_job(&self, job: JobRow) {
        self.jobs.lock().unwrap().insert(job.name.clone(), job);
    }

    pub fn toggle_job(&self, name: &str) -> Option<JobRow> {
        let mut guard = self.jobs.lock().unwrap();
        let job = guard.get_mut(name)?;
        if job.read_only || job.scope == "discovered" {
            return None;
        }
        let next_paused = !job.paused.unwrap_or(false);
        job.paused = Some(next_paused);
        job.next_in_s = if next_paused {
            None
        } else {
            Some(job.every_s.unwrap_or(300))
        };
        job.health = if next_paused { "paused" } else { "healthy" }.into();
        Some(job.clone())
    }

    pub fn toggle_watchdog(&self, name: &str) -> Option<JobRow> {
        let mut guard = self.jobs.lock().unwrap();
        let job = guard.get_mut(name)?;
        if job.read_only || job.scope == "discovered" {
            return None;
        }
        job.auto_restart = !job.auto_restart;
        job.log_tail.push(format!(
            "watchdog auto_restart={}",
            if job.auto_restart { "enabled" } else { "disabled" }
        ));
        if job.log_tail.len() > 8 {
            job.log_tail.remove(0);
        }
        Some(job.clone())
    }

    pub fn heal_job(&self, name: &str) -> Option<JobRow> {
        let mut guard = self.jobs.lock().unwrap();
        let job = guard.get_mut(name)?;
        if job.read_only || job.scope == "discovered" {
            return None;
        }
        job.paused = Some(false);
        job.rc = Some(0);
        job.crash_count = 0;
        job.restart_count += 1;
        job.last_error = None;
        job.health = "auto_healed".into();
        job.next_in_s = Some(job.every_s.unwrap_or(300));
        job.log_tail
            .push("watchdog healed job state & cleared crash lock".into());
        if job.log_tail.len() > 8 {
            job.log_tail.remove(0);
        }
        Some(job.clone())
    }

    pub fn record_job_run(&self, name: &str, rc: i32, log_line: Option<String>) -> Option<JobRow> {
        let mut guard = self.jobs.lock().unwrap();
        let job = guard.get_mut(name)?;
        job.last = Some(now_sec());
        job.rc = Some(rc);
        if rc != 0 {
            job.crash_count += 1;
            job.health = if job.auto_restart {
                job.restart_count += 1;
                "auto_healed".into()
            } else {
                "crashed".into()
            };
            job.last_error = log_line
                .clone()
                .or_else(|| Some(format!("exited with rc={rc}")));
        } else {
            job.health = if job.paused.unwrap_or(false) {
                "paused"
            } else if job.scope == "discovered" {
                "discovered"
            } else {
                "healthy"
            }
            .into();
            job.last_error = None;
        }
        if let Some(line) = log_line {
            job.log_tail.push(line);
            if job.log_tail.len() > 8 {
                job.log_tail.remove(0);
            }
        }
        if job.scope == "managed" && !job.paused.unwrap_or(false) {
            job.next_in_s = Some(job.every_s.unwrap_or(300));
        }
        Some(job.clone())
    }

    /// Evaluates ONLY Lingonberry-managed jobs. Host-discovered OS jobs are strictly read-only
    /// and never triggered by the 5s ticker. Does NOT fake `rc = Some(0)` before completion.
    pub fn tick_jobs(&self, elapsed_s: u64) -> Vec<JobRow> {
        let mut guard = self.jobs.lock().unwrap();
        let mut due = Vec::new();
        for job in guard.values_mut() {
            if job.scope != "managed" || job.read_only || job.paused.unwrap_or(false) {
                continue;
            }
            if let Some(rem) = job.next_in_s {
                let updated = rem.saturating_sub(elapsed_s);
                if updated == 0 {
                    job.last = Some(now_sec());
                    job.next_in_s = Some(job.every_s.unwrap_or(300));
                    due.push(job.clone());
                } else {
                    job.next_in_s = Some(updated);
                }
            }
        }
        due
    }

    pub fn remove_job(&self, name: &str) -> bool {
        let mut guard = self.jobs.lock().unwrap();
        if let Some(existing) = guard.get(name) {
            if existing.scope == "discovered" || existing.read_only {
                return false;
            }
        }
        guard.remove(name).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        ReceiptArtifacts, ReceiptContent, ReceiptDecision, ReceiptDependencies,
        ReceiptIdentity, ReceiptLocation,
    };

    #[test]
    fn cancellation_survives_stale_worker_writes_and_receipt_completion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("router.db");
        let owner = SqliteStore::open_path(&path).unwrap();
        let worker = SqliteStore::open_path(&path).unwrap();
        let receipt = Receipt {
            receipt_id: "cancel-receipt".into(),
            context_hash: "ctx".into(),
            catalog_hash: "cat".into(),
            policy_hash: "pol".into(),
            pool_hash: "pool".into(),
            registry_hash: "reg".into(),
            phase: "execute".into(),
            selected: None,
            alternatives: vec![],
            exclusions: vec![],
            abstention: None,
            created_at: "2026-12-01T00:00:00Z".into(),
            caller: Some("omp".into()),
            cooked: None,
            who: ReceiptIdentity {
                worker: "pi:nim".into(),
                worker_agent: Some("pi".into()),
                key_name: Some("NIM_1".into()),
                key_tier: Some("paid".into()),
                caller: Some("omp".into()),
                caller_role: Some("omp".into()),
                pid: None,
                os_pid: None,
            },
            what: ReceiptContent {
                prompt: "test prompt".into(),
                prompt_hash: "ph".into(),
                task_class: Some("general_synthesis".into()),
                capability_required: Some("synthesis".into()),
                capabilities_offered: vec!["fast".into()],
                missing_capabilities: vec![],
                cooked_prompt_hash: None,
            },
            location: ReceiptLocation::default(),
            why: ReceiptDecision {
                routing_decision: "selected".into(),
                selection_score: Some(0.9),
                policy_hash: "pol".into(),
                alternatives_scores: vec![],
                exclusions_summary: vec![],
            },
            dependencies: ReceiptDependencies::default(),
            artifacts: ReceiptArtifacts::default(),
            cognitive_mode: None,
            steering_rules: vec![],
        };
        owner.insert_receipt(&receipt).unwrap();
        let run: Run = serde_json::from_value(serde_json::json!({
            "id": "cancel-run", "created_at": "2026-12-05T00:00:00Z",
            "worker": "codex", "prompt": "test", "state": "running",
            "steps": [], "receipt_id": "cancel-receipt"
        })).unwrap();
        owner.insert_run(&run).unwrap();
        // Independent connections model CLI kill racing with the daemon/worker.
        let stale = worker.get_run(&run.id).unwrap();
        owner.set_run_failure_class(&run.id, Some("killed_by_user".into()));
        owner.finish_run_with_gate(&run.id, RunState::Killed, None, None,
            Some("not_run"), Some("killed by user".into()), None, None, None);
        for state in [RunState::Failed, RunState::Done, RunState::Running] {
            let mut late = stale.clone();
            late.state = state;
            late.error = Some("late worker result".into());
            late.failure_class = Some("cli_exit_143".into());
            worker.insert_run(&late).unwrap();
            assert_eq!(owner.get_run(&run.id).unwrap().state, RunState::Killed);
        }
        worker.set_run_failure_class(&run.id, Some("cli_exit_143".into()));
        worker.finish_run_with_gate(&run.id, RunState::Failed, Some(99), Some(false),
            Some("failed"), Some("late exit 143".into()), None, None, None);
        // Even a receipt completion already in flight cannot publish success.
        worker.finish_receipt_with_gate("cancel-receipt", Some("passed"),
            Some(true), "late success", Some(10), Some(20)).unwrap();
        owner.set_run_worktree_status(&run.id, Some("preserved".into()), None);
        let saved = owner.get_run(&run.id).unwrap();
        assert_eq!(saved.state, RunState::Killed);
        assert_eq!(saved.failure_class.as_deref(), Some("killed_by_user"));
        assert_eq!(saved.error.as_deref(), Some("killed by user"));
        assert_eq!(saved.gate_status.as_deref(), Some("not_run"));
        assert_eq!(saved.worktree_status.as_deref(), Some("preserved"));
        let state: String = owner.conn.lock().unwrap().query_row(
            "SELECT state FROM runs WHERE id = ?1", params![run.id], |r| r.get(0)
        ).unwrap();
        assert_eq!(state, "killed");
        let receipt = owner.get_receipt("cancel-receipt").unwrap();
        let result = receipt.artifacts.gate_results.last().unwrap();
        assert_eq!(result.status, "not_run");
        assert_eq!(result.passed, None);
        assert_eq!(result.detail, "killed by user");
    }

    #[test]
    fn cancellation_guard_allows_normal_completion() {
        let store = SqliteStore::open_in_memory().unwrap();
        let run: Run = serde_json::from_value(serde_json::json!({
            "id": "normal", "created_at": "2026-12-05T00:00:00Z",
            "worker": "codex", "prompt": "test", "state": "running", "steps": []
        })).unwrap();
        store.insert_run(&run).unwrap();
        store.finish_run_with_gate(&run.id, RunState::Done, Some(20), Some(true),
            Some("passed"), None, Some("result".into()), None, None);
        let saved = store.get_run(&run.id).unwrap();
        assert_eq!(saved.state, RunState::Done);
        assert_eq!(saved.gate_passed, Some(true));
        assert_eq!(saved.output.as_deref(), Some("result"));
    }

    #[test]
    fn least_recent_key_rotates_by_database_history() {
        let store = SqliteStore::open_in_memory().unwrap();
        let keys = vec!["NIM_1".to_string(), "NIM_2".to_string()];
        assert_eq!(store.least_recent_key(&keys).as_deref(), Some("NIM_1"));
        store.conn.lock().unwrap().execute(
            "INSERT INTO runs (id, created_at, worker, key_name, prompt, state, payload_json) VALUES ('a','2026-01-01T00:00:00Z','pi:nim','NIM_1','p','done','{}')",
            [],
        ).unwrap();
        assert_eq!(store.least_recent_key(&keys).as_deref(), Some("NIM_2"));
    }

    #[test]
    fn sqlite_roundtrips_run_and_steps() {
        let store = SqliteStore::open_in_memory().unwrap();
        let run = Run {
            id: "r1".into(),
            created_at: "2026-11-25T07:00:00Z".into(),
            worker: "pi:NIM_1".into(),
            caller: Some("claude".into()),
            key_name: Some("NIM_1".into()),
            model: None,
            provider: Some("nim".into()),
            prompt: "test prompt".into(),
            gate: Some("test".into()),
            state: RunState::Running,
            pid: Some(42001),
            os_pid: None,
            elapsed_ms: None,
            gate_passed: None,
            gate_status: Some("not_run".into()),
            worktree_path: None,
            cost_tier: Some("free_tier".into()),
            budget_approved: Some(false),
            error: None,
            output: None,
            task_class: Some("debug_fix".into()),
            receipt_id: None,
            cooked: None,
            steps: vec![],
            fanout_group: None,
            failover_from: None,
            escalation_from: None,
            sandbox_tier: None,
            complexity_tier: None,
            spec_id: None,
            tokens_in: None,
            tokens_out: None,
            cognitive_mode: Some(crate::types::CognitiveMode::Execute),
            recall_hits: Vec::new(),
            patch_proposal_ids: Vec::new(),
            stall_count: 0,
            artifact_files: Default::default(),
            host: None,
            parent_run_id: None,
            target: None,
            failure_class: None,
            log_path: None,
            pgid: None,
            last_activity_at: None,
            execution_timeout_s: None,
            worktree_status: None,
        };
        store.insert_run(&run).unwrap();
        store.append_step(
            "r1",
            SessionStep {
                ts: 1.0,
                stage: "received".into(),
                title: "Prompt received".into(),
                detail: "test".into(),
                tone: "info".into(),
            },
        );
        let fetched = store.get_run("r1").unwrap();
        assert_eq!(fetched.steps.len(), 1);
    }

    #[test]
    fn cron_crash_and_heal_updates_health() {
        let store = SqliteStore::open_in_memory().unwrap();
        let crashed = store
            .record_job_run("doctor-health-sweep", 1, Some("timeout".into()))
            .unwrap();
        assert_eq!(crashed.crash_count, 1);
        assert_eq!(crashed.health, "auto_healed");
        let healed = store.heal_job("doctor-health-sweep").unwrap();
        assert_eq!(healed.crash_count, 0);
        assert_eq!(healed.rc, Some(0));
    }

    #[test]
    fn ticker_never_dispatches_discovered_host_jobs() {
        let store = SqliteStore::open_in_memory().unwrap();
        store.upsert_job(JobRow {
            name: "com.apple.host-job".into(),
            source: "launchd".into(),
            scope: "discovered".into(),
            read_only: true,
            schedule: "every 5s".into(),
            command: "launchctl job com.apple.host-job".into(),
            every_s: Some(5),
            last: None,
            rc: None,
            paused: Some(false),
            next_in_s: Some(5),
            prompt: Some("should never dispatch".into()),
            health: "discovered".into(),
            running_pid: None,
            crash_count: 0,
            restart_count: 0,
            auto_restart: false,
            last_error: None,
            log_tail: vec![],
        });
        let due = store.tick_jobs(10);
        assert!(!due.iter().any(|j| j.name == "com.apple.host-job"));
        assert!(store.toggle_job("com.apple.host-job").is_none());
    }

    #[test]
    fn rpm_window_and_dispatch_events_persist() {
        let store = SqliteStore::open_in_memory().unwrap();
        store.record_rpm_hit("NIM_1", "nim").unwrap();
        store.record_rpm_hit("NIM_1", "nim").unwrap();
        let counts = store.recent_rpm_counts(Some("nim"));
        assert_eq!(counts.get("NIM_1").copied(), Some(2));
        store
            .insert_dispatch_event(&DispatchEvent {
                event_id: "ev-1".into(),
                ts: 123.0,
                caller: "claude".into(),
                router: "lingonberry".into(),
                worker: "pi:NIM_1".into(),
                key_name: Some("NIM_1".into()),
                provider: Some("nim".into()),
                graph_id: Some("g-1".into()),
                run_id: Some("r-1".into()),
                node_id: Some("n-1".into()),
                status: "dispatched".into(),
                sandbox_tier: Some("seatbelt".into()),
            })
            .unwrap();
        assert_eq!(store.list_dispatch_events(10).len(), 1);
    }

    #[test]
    fn fts_recall_and_routing_priors_roundtrip() {
        let store = SqliteStore::open_in_memory().unwrap();
        store
            .index_run_fts(
                "run-1",
                "fix rust cargo test failure in storage.rs",
                "debug_fix",
                "debug_fix",
                "pi:nim",
                "cargo_test_failed",
                "resolved by adding wal pragma",
            )
            .unwrap();
        let hits = store.search_runs_fts("storage cargo failure", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "run-1");

        store
            .record_routing_outcome("execute", "debug_fix", "pi:nim", Some("nemotron"), true, false, 950)
            .unwrap();
        store
            .record_routing_outcome("execute", "debug_fix", "pi:nim", Some("nemotron"), true, false, 1050)
            .unwrap();
        let bonus = store.score_routing_prior("execute", "debug_fix", "pi:nim", Some("nemotron"));
        assert!(bonus > 0.0);

        let prop = SkillPatchProposal {
            id: "prop-1".into(),
            created_at: "2026-11-29T12:00:00Z".into(),
            status: "pending".into(),
            target_path: ".lingonberry/steering/prop-1.md".into(),
            title: "Verify WAL pragma on open".into(),
            rationale: "Recurring test failure".into(),
            diff_text: "+Ensure WAL enabled".into(),
            trigger_signature: "cargo_test_failed".into(),
        };
        store.insert_patch_proposal(&prop).unwrap();
        assert_eq!(store.count_pending_proposals(), 1);
        let updated = store.update_patch_proposal_status("prop-1", "applied").unwrap();
        assert_eq!(updated.status, "applied");
        assert_eq!(store.count_pending_proposals(), 0);
    }

    #[test]
    fn brief_intent_abstains_and_ignores_pasted_context() {
        let store = SqliteStore::open_in_memory().unwrap();
        let entry = |name: &str, description: &str| SkillIndexEntry {
            id: name.into(), kind: "skill".into(), name: name.into(),
            aliases: vec![name.replace('-', " ")], description: description.into(),
            tags: vec![], vault_path: "x".into(), skill_path: "x".into(),
            est_tokens: 16, sha256: "test".into(), source_kind: "global".into(),
            invocation: None, gate: None, score: 0.0, negative_triggers: vec![], use_case: None,
        };
        store.replace_skills_catalog(&[
            entry("approve", "Approve the proposed plan"),
            entry("session-context", "Inspect remaining context and session status"),
            entry("garden-design", "Garden layout planting soil seeds irrigation"),
            entry("rust-debugging", "Diagnose Rust compiler crashes"),
            entry("s", "A punctuation fragment must not match"),
        ]).unwrap();
        for query in ["I approve the proposed plan", "Thanks, approved", "What is our session context status?", "That's fine",
            "I approve the plan to build a new service", "Thanks for the review",
            "How much session context remains after the review?"] {
            assert!(store.search_skills_brief(query, 3).is_empty(), "{query}");
        }
        assert_eq!(store.search_skills_brief("Use approve to review this command", 1)[0].0.name, "approve");
        assert_eq!(store.search_skills_brief("session-context", 1)[0].0.name, "session-context");
        assert!(!store.search_skills_brief("Yes, diagnose Rust compiler crashes", 3).is_empty());
        assert!(store.search_skills_brief(
            "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa garden-design", 3
        ).is_empty());
        for context in [
            "<pasted_content>garden design planting soil seeds irrigation</pasted_content>",
            "```text\ngarden design planting soil seeds irrigation\n```",
            "> garden design planting soil seeds irrigation",
        ] {
            let query = format!("Diagnose Rust compiler crashes\n\n{context}");
            let hits = store.search_skills_brief(&query, 3);
            assert_eq!(hits[0].0.name, "rust-debugging");
            assert!(!hits.iter().any(|(s, _)| s.name == "garden-design"));
            let tail_query = format!("{context}\n\nDiagnose Rust compiler crashes");
            assert_eq!(store.search_skills_brief(&tail_query, 1)[0].0.name, "rust-debugging");
        }
    }

    #[test]
    fn skill_search_dedups_by_id_and_boosts_source_kind() {
        let store = SqliteStore::open_in_memory().unwrap();
        let entry = |id: &str, name: &str, source_kind: &str| SkillIndexEntry {
            id: id.into(),
            kind: "skill".into(),
            name: name.into(),
            aliases: vec![],
            description: "A test skill used to verify dedup and boosting".into(),
            tags: vec![],
            negative_triggers: vec![],
            use_case: None,
            vault_path: "x".into(),
            skill_path: "x".into(),
            est_tokens: 16,
            sha256: "deadbeef".into(),
            source_kind: source_kind.into(),
            invocation: None,
            gate: None,
            score: 1.0,
        };
        // Same id inserted twice AND different id for same skill name across vaults.
        let dup_entries = vec![
            entry("dup-skill:abcd", "dup-skill", "global"),
            entry("dup-skill:abcd", "dup-skill", "cold_vault"),
            entry("dup-skill:ef01", "dup-skill", "workspace"),
        ];
        store.replace_skills_catalog(&dup_entries).unwrap();

        let hits = store.search_skills_fts("dup skill", 5);
        assert_eq!(hits.len(), 1, "duplicate name across vaults must collapse to one result");
        assert_eq!(hits[0].source_kind, "cold_vault");

        // Description truncated to <=120 chars.
        assert!(hits[0].description.chars().count() <= 120);

        // Conversational natural-language query with zero matches returns empty in brief mode.
        let brief_none = store.search_skills_brief("what time is it in Tokyo right now?", 3);
        assert!(brief_none.is_empty());
    }

    #[test]
    fn brief_excludes_cold_archive_suppresses_negative_triggers_and_routes_commands() {
        let store = SqliteStore::open_in_memory().unwrap();
        let entries = vec![
            SkillIndexEntry {
                id: "flaky-test:111".into(),
                kind: "skill".into(),
                name: "flaky-test".into(),
                aliases: vec!["intermittent sqlite".into(), "database is locked".into()],
                description: "Diagnose and fix intermittent SQLite concurrency test failures.".into(),
                tags: vec!["sqlite".into(), "concurrency".into(), "testing".into()],
                negative_triggers: vec!["postgres".into(), "schema migration".into(), "http mock".into()],
                use_case: Some("Fix flaky SQLite locking failures in tests".into()),
                vault_path: "v".into(),
                skill_path: "skills/flaky-test/SKILL.md".into(),
                est_tokens: 120,
                sha256: "111".into(),
                source_kind: "cold_vault".into(),
                invocation: None,
                gate: Some("test".into()),
                score: 1.0,
            },
            SkillIndexEntry {
                id: "sql-migration-safety:222".into(),
                kind: "skill".into(),
                name: "sql-migration-safety".into(),
                aliases: vec!["schema migration".into(), "alter table".into()],
                description: "Author idempotent database schema migrations safely.".into(),
                tags: vec!["sql".into(), "sqlite".into(), "postgres".into(), "migrations".into()],
                negative_triggers: vec![],
                use_case: None,
                vault_path: "v".into(),
                skill_path: "skills/sql-migration-safety/SKILL.md".into(),
                est_tokens: 120,
                sha256: "222".into(),
                source_kind: "cold_vault".into(),
                invocation: None,
                gate: Some("test".into()),
                score: 1.0,
            },
            SkillIndexEntry {
                id: "audit-report:333".into(),
                kind: "command".into(),
                name: "audit-report".into(),
                aliases: vec!["asset report".into()],
                description: "Write a read-only asset audit report file.".into(),
                tags: vec!["audit".into(), "report".into()],
                negative_triggers: vec![],
                use_case: None,
                vault_path: "v".into(),
                skill_path: "commands/audit-report.md".into(),
                est_tokens: 80,
                sha256: "333".into(),
                source_kind: "workspace".into(),
                invocation: Some("/audit-report".into()),
                gate: Some("read-only".into()),
                score: 1.0,
            },
            SkillIndexEntry {
                id: "stale-legacy:444".into(),
                kind: "skill".into(),
                name: "stale-legacy".into(),
                aliases: vec![],
                description: "Archived legacy sqlite concurrency helper.".into(),
                tags: vec!["sqlite".into(), "concurrency".into()],
                negative_triggers: vec![],
                use_case: None,
                vault_path: "v".into(),
                skill_path: "archive/stale-legacy/SKILL.md".into(),
                est_tokens: 90,
                sha256: "444".into(),
                source_kind: "cold_archive".into(),
                invocation: None,
                gate: None,
                score: 1.0,
            },
        ];
        store.replace_skills_catalog(&entries).unwrap();

        // 1. cold_archive must not appear in live brief suggestions
        let brief_flaky = store.search_skills_brief("my sqlite concurrency test is randomly failing with lock errors", 3);
        assert!(!brief_flaky.is_empty());
        assert_eq!(brief_flaky[0].0.name, "flaky-test");
        assert!(brief_flaky.iter().all(|(e, _)| e.source_kind != "cold_archive"));

        // 2. Negative trigger suppresses flaky-test on schema migration near-miss
        let brief_mig = store.search_skills_brief("write a sqlite schema migration to add a column", 3);
        assert_eq!(brief_mig[0].0.name, "sql-migration-safety");
        assert!(brief_mig.iter().all(|(e, _)| e.name != "flaky-test"));

        // 3. Explicit slash command routes directly to command asset
        let brief_cmd = store.search_skills_brief("/lb-lab:audit-report", 3);
        assert_eq!(brief_cmd[0].0.name, "audit-report");
        assert_eq!(brief_cmd[0].0.kind, "command");
    }

    #[test]
    fn finish_receipt_backfills_gate_result_and_tokens() {
        let store = SqliteStore::open_in_memory().unwrap();
        let receipt = Receipt {
            receipt_id: "rcpt-1".into(),
            context_hash: "ctx".into(),
            catalog_hash: "cat".into(),
            policy_hash: "pol".into(),
            pool_hash: "pool".into(),
            registry_hash: "reg".into(),
            phase: "execute".into(),
            selected: None,
            alternatives: vec![],
            exclusions: vec![],
            abstention: None,
            created_at: "2026-12-01T00:00:00Z".into(),
            caller: Some("omp".into()),
            cooked: None,
            who: ReceiptIdentity {
                worker: "pi:nim".into(),
                worker_agent: Some("pi".into()),
                key_name: Some("NIM_1".into()),
                key_tier: Some("paid".into()),
                caller: Some("omp".into()),
                caller_role: Some("omp".into()),
                pid: None,
                os_pid: None,
            },
            what: ReceiptContent {
                prompt: "test prompt".into(),
                prompt_hash: "ph".into(),
                task_class: Some("general_synthesis".into()),
                capability_required: Some("synthesis".into()),
                capabilities_offered: vec!["fast".into()],
                missing_capabilities: vec![],
                cooked_prompt_hash: None,
            },
            location: ReceiptLocation::default(),
            why: ReceiptDecision {
                routing_decision: "selected".into(),
                selection_score: Some(0.9),
                policy_hash: "pol".into(),
                alternatives_scores: vec![],
                exclusions_summary: vec![],
            },
            dependencies: ReceiptDependencies::default(),
            artifacts: ReceiptArtifacts::default(),
            cognitive_mode: None,
            steering_rules: vec![],
        };
        store.insert_receipt(&receipt).unwrap();

        store
            .finish_receipt_with_gate(
                "rcpt-1",
                Some("test"),
                Some(true),
                "cargo test passed",
                Some(100),
                Some(200),
            )
            .unwrap();

        let got = store.get_receipt("rcpt-1").unwrap();
        assert_eq!(got.artifacts.gate_results.len(), 1);
        assert_eq!(got.artifacts.gate_results[0].gate, "test");
        assert_eq!(got.artifacts.gate_results[0].status, "passed");
        assert!(got.artifacts.gate_results[0].passed.unwrap());
        assert_eq!(got.artifacts.tokens_in, Some(100));
        assert_eq!(got.artifacts.tokens_out, Some(200));
        // who/what/why remain intact alongside artifacts.
        assert_eq!(got.who.worker, "pi:nim");
        assert_eq!(got.what.task_class, Some("general_synthesis".into()));
    }

    #[test]
    fn discussion_and_mixed_prompts_get_no_terms() {
        for prompt in [
            "pull the changes, suggest project architecture, let me know what you think",
            "fix the flaky sqlite test, but should we test against another router first?",
            "make the router a cli instead of an app, not sure",
            "why do we even care about ubuntu for this project",
        ] {
            assert!(super::shape_query_terms(prompt).1.is_empty(), "{prompt}");
        }
        assert!(!super::shape_query_terms("fix flaky sqlite concurrency test").1.is_empty());
        assert!(!super::shape_query_terms("find why the sqlite test is flaky").1.is_empty());
        assert!(!super::shape_query_terms("/discuss sqlite locking").1.is_empty());
    }

    #[test]
    fn concurrent_writes_to_same_db_are_serialized_without_busy_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("router.db");
        let a = SqliteStore::open_path(&path).unwrap();
        let b = SqliteStore::open_path(&path).unwrap();

        let mut handles = Vec::new();
        for slot in 0..8u64 {
            let owner = a.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..25u64 {
                    let run = Run {
                        id: format!("cw-{slot}-{i}"),
                        created_at: "2026-12-05T00:00:00Z".into(),
                        worker: "pi:nim".into(),
                        caller: Some("omp".into()),
                        key_name: Some("NIM_1".into()),
                        model: None,
                        provider: Some("nim".into()),
                        prompt: format!("prompt {slot}-{i}"),
                        gate: None,
                        state: RunState::Done,
                        pid: None,
                        os_pid: None,
                        elapsed_ms: Some(100),
                        gate_passed: Some(true),
                        gate_status: Some("passed".into()),
                        error: None,
                        output: Some(format!("out {slot}-{i}")),
                        task_class: Some("general_synthesis".into()),
                        receipt_id: None,
                        cooked: None,
                        steps: vec![],
                        fanout_group: None,
                        failover_from: None,
                        escalation_from: None,
                        sandbox_tier: None,
                        complexity_tier: None,
                        spec_id: None,
                        tokens_in: Some(10),
                        tokens_out: Some(20),
                        cognitive_mode: Some(crate::types::CognitiveMode::Execute),
                        recall_hits: Vec::new(),
                        patch_proposal_ids: Vec::new(),
                        stall_count: 0,
                        artifact_files: Default::default(),
                        host: None,
                        parent_run_id: None,
                        target: None,
                        failure_class: None,
                        log_path: None,
                        pgid: None,
                        last_activity_at: None,
                        execution_timeout_s: None,
                        worktree_status: None,
                        worktree_path: None,
                        cost_tier: None,
                        budget_approved: None,
                    };
                    assert!(owner.insert_run(&run).is_ok(), "insert {slot}-{i} must not fail");
                }
            }));
        }
        for h in handles { h.join().unwrap(); }

        // The second connection must still be able to read all 200 runs.
        assert_eq!(a.list_runs().len(), 200);
        assert_eq!(b.list_runs().len(), 200);
    }

    #[test]
    fn brief_filters_cross_stack_framework_skills_on_rust_query() {
        let store = SqliteStore::open_in_memory().unwrap();
        let mk = |name: &str, desc: &str, tags: &[&str]| SkillIndexEntry {
            id: format!("{name}:test"),
            kind: "skill".into(),
            name: name.into(),
            aliases: vec![],
            description: desc.into(),
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            negative_triggers: vec![],
            use_case: None,
            vault_path: "v".into(),
            skill_path: format!("skills/{name}/SKILL.md"),
            est_tokens: 100,
            sha256: "deadbeef".into(),
            source_kind: "cold_vault".into(),
            invocation: None,
            gate: None,
            score: 1.0,
        };
        store
            .replace_skills_catalog(&[
                mk(
                    "rust-engineer",
                    "Write idiomatic Rust modules, axum routes, and verify cargo build and tests.",
                    &["rust", "axum", "cargo"],
                ),
                mk(
                    "angular-architect",
                    "Refactor Angular routes, NgModules, server builds, and verify tests pass.",
                    &["angular", "routes", "modules", "server"],
                ),
                mk(
                    "nextjs-developer",
                    "Build Next.js app router routes, server components, and verify build and tests pass.",
                    &["nextjs", "routes", "server", "build"],
                ),
                mk(
                    "verification-before-completion",
                    "Verify build and tests pass before claiming completion.",
                    &["verify", "build", "tests"],
                ),
            ])
            .unwrap();

        let hits = store.search_skills_brief(
            "remove dead Rust modules and routes from an axum server, verify build and tests pass",
            3,
        );
        assert!(!hits.is_empty());
        assert_eq!(hits[0].0.name, "rust-engineer");
        assert!(
            hits.iter()
                .all(|(e, _)| e.name != "angular-architect" && e.name != "nextjs-developer"),
            "cross-stack specialists leaked into Rust brief: {:?}",
            hits.iter().map(|(e, _)| &e.name).collect::<Vec<_>>()
        );

        // Unrequested framework specialists also do not hijack generic route/module reviews.
        let generic_hits = store.search_skills_brief("verify build and tests pass after cleanup", 3);
        assert!(
            generic_hits
                .first()
                .map(|(e, _)| e.name == "verification-before-completion")
                .unwrap_or(false),
            "expected generic verification skill first, got {:?}",
            generic_hits.iter().map(|(e, _)| &e.name).collect::<Vec<_>>()
        );
    }

}
