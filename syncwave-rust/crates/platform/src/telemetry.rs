use crate::SafeError;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub fn init() -> Result<(), SafeError> {
    // Do not enable driver debug logs that can include endpoints or SQL details.
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            "syncwave_platform=info,syncwave_identity=info,syncwave_collaboration=info,syncwave_realtime=info,syncwave_files=info,syncwave_social=info,syncwave_notifications=info",
        )
        .try_init()
        .map_err(|_| SafeError("telemetry_initialization_failed"))
}

#[derive(Default)]
pub struct Metrics {
    pub live: AtomicU64,
    pub ready_ok: AtomicU64,
    pub ready_degraded: AtomicU64,
    pub ready_unavailable: AtomicU64,
    pub requests: AtomicU64,
    counters: Mutex<BTreeMap<&'static str, u64>>,
    gauges: Mutex<BTreeMap<&'static str, u64>>,
}

impl Metrics {
    /// Adds to a low-cardinality service metric. Names must be static so a
    /// request cannot grow the map. Never pass user, request, file, or body
    /// values here.
    pub fn counter_inc(&self, name: &'static str) {
        let mut counters = self
            .counters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *counters.entry(name).or_default() += 1;
    }

    /// Records a bounded service gauge such as outbox pending/failed/age.
    pub fn gauge_set(&self, name: &'static str, value: u64) {
        let mut gauges = self
            .gauges
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        gauges.insert(name, value);
    }

    pub fn render(&self, pool: Option<&sqlx::PgPool>) -> String {
        let mut text = String::from("# TYPE syncwave_http_requests_total counter\n");
        text.push_str(&format!(
            "syncwave_http_requests_total {}\n",
            self.requests.load(Ordering::Relaxed)
        ));
        text.push_str("# TYPE syncwave_health_requests_total counter\n");
        for (endpoint, status, count) in [
            ("live", "ok", &self.live),
            ("ready", "ok", &self.ready_ok),
            ("ready", "degraded", &self.ready_degraded),
            ("ready", "unavailable", &self.ready_unavailable),
        ] {
            text.push_str(&format!("syncwave_health_requests_total{{endpoint=\"{endpoint}\",status=\"{status}\"}} {}\n", count.load(Ordering::Relaxed)));
        }
        if let Some(pool) = pool {
            text.push_str(&format!("# TYPE syncwave_pg_pool_connections gauge\nsyncwave_pg_pool_connections {}\n# TYPE syncwave_pg_pool_idle gauge\nsyncwave_pg_pool_idle {}\n# TYPE syncwave_pg_pool_max gauge\nsyncwave_pg_pool_max {}\n", pool.size(), pool.num_idle(), crate::config::PG_POOL_MAX));
        }
        let counters = self
            .counters
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (name, value) in counters.iter() {
            text.push_str(&format!("# TYPE {name} counter\n{name} {value}\n"));
        }
        let gauges = self
            .gauges
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (name, value) in gauges.iter() {
            text.push_str(&format!("# TYPE {name} gauge\n{name} {value}\n"));
        }
        text
    }
}
