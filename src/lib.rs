pub mod ai;
pub mod config;
pub mod engine;
pub mod install;
pub mod logging;
pub mod power;
pub mod probe;
pub mod rules;
pub mod setup;
pub mod ui;
pub mod win;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
