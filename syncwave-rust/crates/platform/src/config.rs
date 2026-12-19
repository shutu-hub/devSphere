use crate::SafeError;
use std::{net::SocketAddr, time::Duration};
use url::Url;

pub const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
pub const READY_TIMEOUT: Duration = Duration::from_secs(2);
pub const EXIT_TIMEOUT: Duration = Duration::from_secs(5);
pub const PG_POOL_MAX: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Identity,
    Collaboration,
    Realtime,
    Notifications,
    Files,
    Social,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Collaboration => "collaboration",
            Self::Realtime => "realtime",
            Self::Notifications => "notifications",
            Self::Files => "files",
            Self::Social => "social",
        }
    }

    pub fn port(self) -> u16 {
        match self {
            Self::Identity => 17001,
            Self::Collaboration => 17002,
            Self::Realtime => 17003,
            Self::Notifications => 17004,
            Self::Files => 17005,
            Self::Social => 17006,
        }
    }

    pub fn pg_role(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Identity => Some(("syncwave_identity", "syncwave_identity_runtime")),
            Self::Collaboration => {
                Some(("syncwave_collaboration", "syncwave_collaboration_runtime"))
            }
            Self::Realtime => None,
            Self::Notifications => {
                Some(("syncwave_notifications", "syncwave_notifications_runtime"))
            }
            Self::Files => Some(("syncwave_files", "syncwave_files_runtime")),
            Self::Social => Some(("syncwave_social", "syncwave_social_runtime")),
        }
    }

    pub fn migrator_role(self) -> Option<&'static str> {
        match self {
            Self::Identity => Some("syncwave_identity_migrator"),
            Self::Collaboration => Some("syncwave_collaboration_migrator"),
            Self::Realtime => None,
            Self::Notifications => Some("syncwave_notifications_migrator"),
            Self::Files => Some("syncwave_files_migrator"),
            Self::Social => Some("syncwave_social_migrator"),
        }
    }

    pub fn migrate_env_key(self) -> Option<&'static str> {
        match self {
            Self::Identity => Some("SYNCWAVE_IDENTITY_MIGRATE_POSTGRES_URL"),
            Self::Collaboration => Some("SYNCWAVE_COLLABORATION_MIGRATE_POSTGRES_URL"),
            Self::Realtime => None,
            Self::Notifications => Some("SYNCWAVE_NOTIFICATIONS_MIGRATE_POSTGRES_URL"),
            Self::Files => Some("SYNCWAVE_FILES_MIGRATE_POSTGRES_URL"),
            Self::Social => Some("SYNCWAVE_SOCIAL_MIGRATE_POSTGRES_URL"),
        }
    }
}

// No Debug implementation: endpoint URLs can contain passwords.
#[derive(Clone)]
pub struct Config {
    pub service: Service,
    pub bind: SocketAddr,
    pub postgres: Option<String>,
    pub redis: Option<String>,
    /// Business-scoped Redis connection (Identity WS tickets); health probes use `redis`.
    pub redis_business: Option<String>,
    pub nats: Option<String>,
    pub nats_user: Option<String>,
    pub nats_password: Option<String>,
}

impl Config {
    pub fn from_env(service: Service) -> Result<Self, SafeError> {
        Self::load(service, |name| std::env::var(name).ok())
    }

    pub fn load(service: Service, get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let bind = get("SYNCWAVE_BIND")
            .unwrap_or_else(|| format!("127.0.0.1:{}", service.port()))
            .parse::<SocketAddr>()
            .map_err(|_| SafeError("config_invalid_bind"))?;
        let required_url = |key: &str, schemes: &[&str]| -> Result<String, SafeError> {
            let raw = get(key)
                .filter(|s| !s.trim().is_empty())
                .ok_or(SafeError("config_missing_endpoint"))?;
            let url = Url::parse(&raw).map_err(|_| SafeError("config_invalid_endpoint"))?;
            if !schemes.contains(&url.scheme())
                || url.host_str().is_none()
                || url.fragment().is_some()
            {
                return Err(SafeError("config_invalid_endpoint"));
            }
            Ok(raw)
        };
        let postgres = if let Some((database, role)) = service.pg_role() {
            let raw = required_url("SYNCWAVE_POSTGRES_URL", &["postgres", "postgresql"])?;
            let parsed = Url::parse(&raw).map_err(|_| SafeError("config_invalid_endpoint"))?;
            if parsed.path().trim_start_matches('/') != database
                || parsed.username() != role
                || parsed.password().is_none()
            {
                return Err(SafeError("config_postgres_owner_mismatch"));
            }
            // Avoid query parameters overriding validated user/database/connection settings.
            if parsed.query().is_some() {
                return Err(SafeError("config_postgres_query_not_allowed"));
            }
            Some(raw)
        } else {
            if get("SYNCWAVE_POSTGRES_URL").is_some() {
                return Err(SafeError("config_realtime_has_no_postgres"));
            }
            None
        };
        let redis = match service {
            Service::Identity | Service::Realtime => {
                Some(required_url("SYNCWAVE_REDIS_URL", &["redis"])?)
            }
            Service::Collaboration | Service::Files | Service::Social | Service::Notifications => {
                None
            }
        };
        if service == Service::Files && get("SYNCWAVE_REDIS_URL").is_some() {
            return Err(SafeError("config_files_has_no_redis"));
        }
        if service == Service::Social && get("SYNCWAVE_REDIS_URL").is_some() {
            return Err(SafeError("config_social_has_no_redis"));
        }
        if service == Service::Notifications && get("SYNCWAVE_REDIS_URL").is_some() {
            return Err(SafeError("config_notifications_has_no_redis"));
        }
        if let Some(raw) = &redis {
            let endpoint = Url::parse(raw).map_err(|_| SafeError("config_invalid_endpoint"))?;
            if endpoint.username() != "health"
                || endpoint.password().is_none()
                || endpoint.query().is_some()
            {
                return Err(SafeError("config_invalid_redis_credentials"));
            }
        }
        let business_role = match service {
            Service::Identity => Some("identity"),
            Service::Realtime => Some("realtime"),
            Service::Collaboration | Service::Files | Service::Social | Service::Notifications => {
                None
            }
        };
        let redis_business = if let Some(role) = business_role {
            let raw = get("SYNCWAVE_BUSINESS_REDIS_URL")
                .filter(|s| !s.trim().is_empty())
                .ok_or(SafeError("config_missing_business_redis"))?;
            let endpoint =
                Url::parse(&raw).map_err(|_| SafeError("config_invalid_business_redis"))?;
            if endpoint.scheme() != "redis"
                || endpoint.host_str().is_none()
                || endpoint.fragment().is_some()
                || endpoint.query().is_some()
            {
                return Err(SafeError("config_invalid_business_redis"));
            }
            if endpoint.username() != role || endpoint.password().is_none() {
                return Err(SafeError("config_invalid_business_redis_credentials"));
            }
            Some(raw)
        } else {
            if get("SYNCWAVE_BUSINESS_REDIS_URL").is_some() {
                return Err(SafeError("config_business_redis_not_allowed"));
            }
            None
        };
        let nats = match service {
            Service::Collaboration | Service::Realtime | Service::Notifications => {
                Some(required_url("SYNCWAVE_NATS_URL", &["nats"])?)
            }
            Service::Identity | Service::Files | Service::Social => None,
        };
        if service == Service::Files && get("SYNCWAVE_NATS_URL").is_some() {
            return Err(SafeError("config_files_has_no_nats"));
        }
        if service == Service::Social && get("SYNCWAVE_NATS_URL").is_some() {
            return Err(SafeError("config_social_has_no_nats"));
        }
        let (nats_user, nats_password) = if nats.is_some() {
            let user = get("SYNCWAVE_NATS_USER")
                .filter(|s| !s.is_empty())
                .ok_or(SafeError("config_missing_nats_credentials"))?;
            let password = get("SYNCWAVE_NATS_PASSWORD")
                .filter(|s| !s.is_empty())
                .ok_or(SafeError("config_missing_nats_credentials"))?;
            if user != "health" {
                return Err(SafeError("config_nats_runtime_user_mismatch"));
            }
            let endpoint = Url::parse(
                nats.as_deref()
                    .ok_or(SafeError("config_missing_endpoint"))?,
            )
            .map_err(|_| SafeError("config_invalid_endpoint"))?;
            if !endpoint.username().is_empty()
                || endpoint.password().is_some()
                || endpoint.query().is_some()
            {
                return Err(SafeError("config_nats_credentials_must_be_separate"));
            }
            (Some(user), Some(password))
        } else {
            (None, None)
        };
        Ok(Self {
            service,
            bind,
            postgres,
            redis,
            redis_business,
            nats,
            nats_user,
            nats_password,
        })
    }
}
