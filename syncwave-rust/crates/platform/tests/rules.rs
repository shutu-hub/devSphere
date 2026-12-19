use std::collections::BTreeMap;
use syncwave_platform::{
    config::{Config, Service},
    health::{summarize, Check, CheckStatus, Dependencies, ExternalProbe, ProbeFuture},
    migrations::validate_migration_endpoint,
};

fn identity_values() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "SYNCWAVE_POSTGRES_URL".into(),
            "postgres://syncwave_identity_runtime:secret@localhost:15432/syncwave_identity".into(),
        ),
        (
            "SYNCWAVE_REDIS_URL".into(),
            "redis://health:secret@localhost:16379/".into(),
        ),
        (
            "SYNCWAVE_BUSINESS_REDIS_URL".into(),
            "redis://identity:secret@localhost:16379/".into(),
        ),
    ])
}

fn realtime_values() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "SYNCWAVE_REDIS_URL".into(),
            "redis://health:secret@localhost:16379/".into(),
        ),
        (
            "SYNCWAVE_BUSINESS_REDIS_URL".into(),
            "redis://realtime:secret@localhost:16379/".into(),
        ),
        ("SYNCWAVE_NATS_URL".into(), "nats://localhost:14222".into()),
        ("SYNCWAVE_NATS_USER".into(), "health".into()),
        ("SYNCWAVE_NATS_PASSWORD".into(), "secret".into()),
    ])
}

#[test]
fn configuration_missing_and_invalid_are_safe() {
    for values in [
        BTreeMap::<String, String>::new(),
        BTreeMap::from([("SYNCWAVE_POSTGRES_URL".into(), "not-a-url-secret".into())]),
        BTreeMap::from([("SYNCWAVE_BIND".into(), "secret-invalid".into())]),
    ] {
        let error = Config::load(Service::Identity, |key| values.get(key).cloned())
            .err()
            .expect("invalid config must fail");
        assert!(error.0.starts_with("config_"));
        assert!(!error.to_string().contains("secret"));
    }
}

#[test]
fn role_map_rejects_cross_database_admin_and_realtime_pg() {
    for url in [
        "postgres://syncwave_identity_runtime:secret@localhost/syncwave_collaboration",
        "postgres://syncwave_fixture_admin:secret@localhost/syncwave_identity",
        "postgres://syncwave_identity_runtime:secret@localhost/syncwave_identity?user=syncwave_fixture_admin",
    ] {
        let mut values = identity_values();
        values.insert("SYNCWAVE_POSTGRES_URL".into(), url.into());
        assert!(Config::load(Service::Identity, |key| values.get(key).cloned()).is_err());
    }
    assert!(Config::load(Service::Realtime, |key| identity_values().get(key).cloned()).is_err());
    assert!(Config::load(Service::Identity, |key| identity_values().get(key).cloned()).is_ok());
    assert_eq!(Service::Realtime.pg_role(), None);
}

#[test]
fn required_optional_status_matrix_and_no_secret_schema() {
    for (required, expected) in [(true, "unavailable"), (false, "degraded")] {
        for status in [CheckStatus::Unavailable, CheckStatus::Timeout] {
            let health = summarize(
                Service::Identity,
                BTreeMap::from([("redis", Check { required, status })]),
            );
            assert_eq!(health.status, expected);
            let body = serde_json::to_value(&health).unwrap();
            assert!(body["request_id"].as_str().unwrap().len() > 20);
            assert!(body["checks"]["redis"]["status"].is_string());
            for forbidden in ["password", "dsn", "stack", "token", "postgres://"] {
                assert!(!body.to_string().contains(forbidden));
            }
            assert_eq!(body.as_object().unwrap().len(), 4);
        }
    }
    assert_eq!(
        summarize(
            Service::Identity,
            BTreeMap::from([(
                "postgres",
                Check {
                    required: true,
                    status: CheckStatus::Ok
                }
            )])
        )
        .status,
        "ok"
    );
}

#[test]
fn migration_endpoints_require_dedicated_migrator_roles_and_exact_database() {
    let valid = "postgres://syncwave_identity_migrator:secret@localhost:25432/syncwave_identity";
    assert!(validate_migration_endpoint(Service::Identity, valid).is_ok());
    for invalid in [
        "postgres://syncwave_identity_runtime:secret@localhost/syncwave_identity",
        "postgres://syncwave_identity_migrator:secret@localhost/syncwave_collaboration",
        "postgres://syncwave_identity_migrator@localhost/syncwave_identity",
        "mysql://syncwave_identity_migrator:secret@localhost/syncwave_identity",
        "postgres://syncwave_identity_migrator:secret@localhost/syncwave_identity?user=syncwave_fixture_admin",
        "not-a-url-secret",
    ] {
        let error = validate_migration_endpoint(Service::Identity, invalid)
            .expect_err("invalid migration URL must fail");
        assert!(error.0.starts_with("migration_"));
        assert!(!error.to_string().contains("secret"));
    }
    assert!(validate_migration_endpoint(Service::Realtime, valid).is_err());

    let mut values = identity_values();
    values.insert(
        "SYNCWAVE_POSTGRES_URL".into(),
        "postgres://syncwave_identity_migrator:secret@localhost/syncwave_identity".into(),
    );
    assert!(Config::load(Service::Identity, |key| values.get(key).cloned()).is_err());
}

#[test]
fn identity_business_redis_is_required_and_bound_to_identity_acl_role() {
    let mut values = identity_values();
    values.remove("SYNCWAVE_BUSINESS_REDIS_URL");
    let Err(error) = Config::load(Service::Identity, |key| values.get(key).cloned()) else {
        panic!("missing business Redis must fail");
    };
    assert_eq!(error.0, "config_missing_business_redis");

    let mut values = identity_values();
    values.insert(
        "SYNCWAVE_BUSINESS_REDIS_URL".into(),
        "redis://health:secret@localhost:16379/".into(),
    );
    let Err(error) = Config::load(Service::Identity, |key| values.get(key).cloned()) else {
        panic!("wrong business Redis role must fail");
    };
    assert_eq!(error.0, "config_invalid_business_redis_credentials");

    let mut values = identity_values();
    values.insert(
        "SYNCWAVE_BUSINESS_REDIS_URL".into(),
        "redis://identity:secret@localhost:16379/?db=1".into(),
    );
    let Err(error) = Config::load(Service::Identity, |key| values.get(key).cloned()) else {
        panic!("business Redis query override must fail");
    };
    assert_eq!(error.0, "config_invalid_business_redis");
}

#[test]
fn realtime_business_redis_is_required_and_bound_to_realtime_acl_role() {
    assert!(Config::load(Service::Realtime, |key| realtime_values().get(key).cloned()).is_ok());

    let mut values = realtime_values();
    values.remove("SYNCWAVE_BUSINESS_REDIS_URL");
    let Err(error) = Config::load(Service::Realtime, |key| values.get(key).cloned()) else {
        panic!("missing Realtime business Redis must fail");
    };
    assert_eq!(error.0, "config_missing_business_redis");

    let mut values = realtime_values();
    values.insert(
        "SYNCWAVE_BUSINESS_REDIS_URL".into(),
        "redis://identity:secret@localhost:16379/".into(),
    );
    let Err(error) = Config::load(Service::Realtime, |key| values.get(key).cloned()) else {
        panic!("wrong Realtime business Redis role must fail");
    };
    assert_eq!(error.0, "config_invalid_business_redis_credentials");
}

#[test]
fn files_service_defaults_roles_and_config_validation() {
    assert_eq!(Service::Files.name(), "files");
    assert_eq!(Service::Files.port(), 17005);
    assert_eq!(
        Service::Files.pg_role(),
        Some(("syncwave_files", "syncwave_files_runtime"))
    );
    assert_eq!(
        Service::Files.migrator_role(),
        Some("syncwave_files_migrator")
    );
    assert_eq!(
        Service::Files.migrate_env_key(),
        Some("SYNCWAVE_FILES_MIGRATE_POSTGRES_URL")
    );
    let values = BTreeMap::from([(
        "SYNCWAVE_POSTGRES_URL".to_string(),
        "postgres://syncwave_files_runtime:secret@localhost:25432/syncwave_files".to_string(),
    )]);
    let config = Config::load(Service::Files, |key| values.get(key).cloned())
        .expect("files server needs only postgres URL");
    assert_eq!(config.bind.to_string(), "127.0.0.1:17005");
    assert!(config.redis.is_none());
    assert!(config.redis_business.is_none());
    assert!(config.nats.is_none());

    let mut wrong_db = values.clone();
    wrong_db.insert(
        "SYNCWAVE_POSTGRES_URL".to_string(),
        "postgres://syncwave_files_runtime:secret@localhost:25432/syncwave_collaboration"
            .to_string(),
    );
    let Err(error) = Config::load(Service::Files, |key| wrong_db.get(key).cloned()) else {
        panic!("wrong database must fail");
    };
    assert_eq!(error.0, "config_postgres_owner_mismatch");
    let mut wrong_role = values.clone();
    wrong_role.insert(
        "SYNCWAVE_POSTGRES_URL".to_string(),
        "postgres://syncwave_files_migrator:secret@localhost:25432/syncwave_files".to_string(),
    );
    let Err(error) = Config::load(Service::Files, |key| wrong_role.get(key).cloned()) else {
        panic!("wrong role must fail");
    };
    assert_eq!(error.0, "config_postgres_owner_mismatch");
    let mut with_redis = values.clone();
    with_redis.insert(
        "SYNCWAVE_REDIS_URL".to_string(),
        "redis://health:secret@localhost:16379/".to_string(),
    );
    let Err(error) = Config::load(Service::Files, |key| with_redis.get(key).cloned()) else {
        panic!("Files must reject Redis configuration");
    };
    assert_eq!(error.0, "config_files_has_no_redis");
    let mut with_nats = values.clone();
    with_nats.insert(
        "SYNCWAVE_NATS_URL".to_string(),
        "nats://localhost:14222".to_string(),
    );
    let Err(error) = Config::load(Service::Files, |key| with_nats.get(key).cloned()) else {
        panic!("Files must reject NATS configuration");
    };
    assert_eq!(error.0, "config_files_has_no_nats");
    let valid_migrate = "postgres://syncwave_files_migrator:secret@localhost:25432/syncwave_files";
    assert!(validate_migration_endpoint(Service::Files, valid_migrate).is_ok());
    assert!(validate_migration_endpoint(
        Service::Files,
        "postgres://syncwave_files_runtime:secret@localhost:25432/syncwave_files"
    )
    .is_err());
    assert!(validate_migration_endpoint(Service::Realtime, valid_migrate).is_err());
}

#[test]
fn social_service_defaults_roles_and_config_validation() {
    assert_eq!(Service::Social.name(), "social");
    assert_eq!(Service::Social.port(), 17006);
    assert_eq!(
        Service::Social.pg_role(),
        Some(("syncwave_social", "syncwave_social_runtime"))
    );
    assert_eq!(
        Service::Social.migrator_role(),
        Some("syncwave_social_migrator")
    );
    assert_eq!(
        Service::Social.migrate_env_key(),
        Some("SYNCWAVE_SOCIAL_MIGRATE_POSTGRES_URL")
    );
    let values = BTreeMap::from([(
        "SYNCWAVE_POSTGRES_URL".to_string(),
        "postgres://syncwave_social_runtime:secret@localhost:15432/syncwave_social".to_string(),
    )]);
    let config = Config::load(Service::Social, |key| values.get(key).cloned())
        .expect("social server needs only postgres URL for platform config");
    assert_eq!(config.bind.to_string(), "127.0.0.1:17006");
    assert!(config.redis.is_none());
    assert!(config.redis_business.is_none());
    assert!(config.nats.is_none());

    let mut with_redis = values.clone();
    with_redis.insert(
        "SYNCWAVE_REDIS_URL".to_string(),
        "redis://health:secret@localhost:16379/".to_string(),
    );
    let Err(error) = Config::load(Service::Social, |key| with_redis.get(key).cloned()) else {
        panic!("Social must reject Redis configuration");
    };
    assert_eq!(error.0, "config_social_has_no_redis");
    let mut with_nats = values.clone();
    with_nats.insert(
        "SYNCWAVE_NATS_URL".to_string(),
        "nats://localhost:14222".to_string(),
    );
    let Err(error) = Config::load(Service::Social, |key| with_nats.get(key).cloned()) else {
        panic!("Social must reject NATS configuration");
    };
    assert_eq!(error.0, "config_social_has_no_nats");
    let valid_migrate =
        "postgres://syncwave_social_migrator:secret@localhost:15432/syncwave_social";
    assert!(validate_migration_endpoint(Service::Social, valid_migrate).is_ok());
    assert!(validate_migration_endpoint(
        Service::Social,
        "postgres://syncwave_social_runtime:secret@localhost:15432/syncwave_social"
    )
    .is_err());
}

#[test]
fn notifications_service_defaults_roles_and_config_validation() {
    assert_eq!(Service::Notifications.name(), "notifications");
    assert_eq!(Service::Notifications.port(), 17004);
    assert_eq!(
        Service::Notifications.pg_role(),
        Some(("syncwave_notifications", "syncwave_notifications_runtime"))
    );
    assert_eq!(
        Service::Notifications.migrator_role(),
        Some("syncwave_notifications_migrator")
    );
    assert_eq!(
        Service::Notifications.migrate_env_key(),
        Some("SYNCWAVE_NOTIFICATIONS_MIGRATE_POSTGRES_URL")
    );
    let values = BTreeMap::from([
        (
            "SYNCWAVE_POSTGRES_URL".to_string(),
            "postgres://syncwave_notifications_runtime:secret@localhost:29432/syncwave_notifications"
                .to_string(),
        ),
        ("SYNCWAVE_NATS_URL".to_string(), "nats://localhost:14222".to_string()),
        ("SYNCWAVE_NATS_USER".to_string(), "health".to_string()),
        ("SYNCWAVE_NATS_PASSWORD".to_string(), "secret".to_string()),
    ]);
    let config = Config::load(Service::Notifications, |key| values.get(key).cloned())
        .expect("notifications server needs postgres and nats");
    assert_eq!(config.bind.to_string(), "127.0.0.1:17004");
    assert!(config.redis.is_none());
    assert!(config.redis_business.is_none());
    assert_eq!(config.nats.as_deref(), Some("nats://localhost:14222"));
    assert_eq!(config.nats_user.as_deref(), Some("health"));

    let mut missing_nats = values.clone();
    missing_nats.remove("SYNCWAVE_NATS_URL");
    assert!(Config::load(Service::Notifications, |key| missing_nats.get(key).cloned()).is_err());

    let mut wrong_nats_user = values.clone();
    wrong_nats_user.insert("SYNCWAVE_NATS_USER".to_string(), "fixture".to_string());
    let Err(error) = Config::load(Service::Notifications, |key| {
        wrong_nats_user.get(key).cloned()
    }) else {
        panic!("notifications must require health NATS credentials");
    };
    assert_eq!(error.0, "config_nats_runtime_user_mismatch");

    let mut with_redis = values.clone();
    with_redis.insert(
        "SYNCWAVE_REDIS_URL".to_string(),
        "redis://health:secret@localhost:16379/".to_string(),
    );
    let Err(error) = Config::load(Service::Notifications, |key| with_redis.get(key).cloned())
    else {
        panic!("notifications scaffold must reject unconfigured Redis");
    };
    assert_eq!(error.0, "config_notifications_has_no_redis");

    let valid_migrate =
        "postgres://syncwave_notifications_migrator:secret@localhost:29432/syncwave_notifications";
    assert!(validate_migration_endpoint(Service::Notifications, valid_migrate).is_ok());
    assert!(validate_migration_endpoint(
        Service::Notifications,
        "postgres://syncwave_notifications_runtime:secret@localhost:29432/syncwave_notifications"
    )
    .is_err());
}

#[tokio::test]
async fn external_required_probe_is_visible_in_ready_health_and_optional_probe_degrades() {
    let config = Config {
        service: Service::Files,
        bind: "127.0.0.1:0".parse().unwrap(),
        postgres: None,
        redis: None,
        redis_business: None,
        nats: None,
        nats_user: None,
        nats_password: None,
    };
    let deps = Dependencies::start(&config).await.unwrap();
    let failing = ExternalProbe {
        name: "object_storage",
        required: true,
        probe: std::sync::Arc::new(|| -> ProbeFuture {
            Box::pin(async { Err(syncwave_platform::SafeError("probe_failed")) })
        }),
    };
    deps.register_probe(failing);
    let health = deps.check().await;
    assert_eq!(health.status, "unavailable");
    assert_eq!(health.service, "files");
    assert_eq!(
        health.checks["object_storage"].status,
        CheckStatus::Unavailable
    );
    assert!(health.checks["object_storage"].required);
    let body = serde_json::to_string(&health).unwrap();
    assert!(!body.contains("probe_failed"));
    let passing = ExternalProbe {
        name: "object_storage",
        required: true,
        probe: std::sync::Arc::new(|| -> ProbeFuture { Box::pin(async { Ok(()) }) }),
    };
    deps.register_probe(passing);
    assert_eq!(deps.check().await.status, "ok");
    let optional = ExternalProbe {
        name: "optional_dependency",
        required: false,
        probe: std::sync::Arc::new(|| -> ProbeFuture {
            Box::pin(async { Err(syncwave_platform::SafeError("probe_failed")) })
        }),
    };
    deps.register_probe(optional);
    let health = deps.check().await;
    assert_eq!(health.status, "degraded");
    assert!(!health.checks["optional_dependency"].required);
    deps.close().await;
}
