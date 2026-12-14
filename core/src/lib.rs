pub mod agents;
pub mod capabilities;
pub mod channels;
pub mod check;
pub mod chopper;
pub mod config;
pub mod cron;
pub mod discovery;
pub mod env_scope;
pub mod events;
pub mod graph_builder;
pub mod harness;
pub mod transcript_scan;
pub mod hermes;
pub mod hygiene;
pub mod keychain;
pub mod keys_refresh;
pub mod secret_file;
pub mod library;
pub mod lint;
pub mod mcp;
pub mod registry;
pub mod sandbox;
pub mod server;
pub mod smart;
pub mod spec_engine;
pub mod storage;
pub mod stores;
pub mod style;
pub mod swarm;
pub mod types;
pub mod watchdog;

/// Tests that change LINGONBERRY_HOME must hold this: the environment is process-wide.
#[cfg(test)]
pub(crate) static HOME_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
