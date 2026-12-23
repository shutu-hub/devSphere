pub mod config;
pub mod health;
pub mod id;
pub mod migrations;
pub mod rtc_delivery;
pub mod server;
pub mod shutdown;
pub mod telemetry;

/// Stable public diagnostics deliberately never carry driver errors or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafeError(pub &'static str);

impl std::fmt::Display for SafeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for SafeError {}
