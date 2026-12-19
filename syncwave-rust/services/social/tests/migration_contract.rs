#![cfg(feature = "integration")]

use sqlx::{postgres::PgPoolOptions, PgPool};
use std::time::Duration;
use syncwave_platform::id::random_correlation_id;
use url::Url;

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing real Social test environment: {name}"))
}

async fn connect(url: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await
        .expect("test role connects")
}

fn admin_base_url(migrate_url: &str) -> Url {
    let mut url = Url::parse(migrate_url).expect("valid migrate URL");
    url.set_username("syncwave_fixture_admin")
        .expect("admin username");
    url.set_password(Some(&required("PG_ADMIN_PASSWORD")))
        .expect("admin password");
    url.set_path("/syncwave_fixture_admin");
    url
}

async fn create_temp_database(
    admin_base: &Url,
    migrate_url: &str,
    runtime_url: &str,
    tag: &str,
) -> (String, PgPool, Url, Url) {
    let name = format!("syncwave_social_{tag}_{}", &random_correlation_id()[..12]);
    let admin = connect(admin_base.as_str()).await;
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .expect("create temp database");
    sqlx::query(&format!(
        "GRANT CONNECT ON DATABASE {name} TO syncwave_social_migrator, syncwave_social_runtime"
    ))
    .execute(&admin)
    .await
    .expect("grant temp connect");
    let mut schema_admin = admin_base.clone();
    schema_admin.set_path(&format!("/{name}"));
    let schema_admin_pool = connect(schema_admin.as_str()).await;
    for sql in [
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        "GRANT USAGE, CREATE ON SCHEMA public TO syncwave_social_migrator",
        "GRANT USAGE ON SCHEMA public TO syncwave_social_runtime",
    ] {
        sqlx::query(sql)
            .execute(&schema_admin_pool)
            .await
            .expect("prepare temp schema privileges");
    }
    schema_admin_pool.close().await;
    let mut migrator_url = Url::parse(migrate_url).expect("valid migrate URL");
    migrator_url.set_path(&format!("/{name}"));
    let mut fresh_runtime_url = Url::parse(runtime_url).expect("valid runtime URL");
    fresh_runtime_url.set_path(&format!("/{name}"));
    (name, admin, migrator_url, fresh_runtime_url)
}

async fn drop_temp_database(admin: &PgPool, name: &str) {
    sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .execute(admin)
        .await
        .expect("drop temp database");
}

#[tokio::test]
async fn social_migration_applies_and_repeats_with_migrator_role() {
    let url = required("SYNCWAVE_TEST_SOCIAL_MIGRATE_POSTGRES_URL");
    let pool = connect(&url).await;
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        identity,
        (
            "syncwave_social_migrator".to_string(),
            "syncwave_social".to_string()
        )
    );
    let migrator = sqlx::migrate!("./migrations");
    migrator.run(&pool).await.expect("first migration");
    migrator
        .run(&pool)
        .await
        .expect("repeat migration is a no-op");
    let applied: Vec<(i64, bool)> =
        sqlx::query_as("SELECT version, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(applied, vec![(1, true)]);
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations' ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        tables,
        vec![
            "moment_comments",
            "moment_covers",
            "moment_likes",
            "moment_media",
            "moment_privacy",
            "moment_targets",
            "moments",
            "outbox_events"
        ]
    );
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(foreign_keys, 0);
    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(uuid_columns, 0);
    let runtime_dml_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (VALUES \
           ('moments'),('moment_media'),('moment_targets'),('moment_privacy'), \
           ('moment_likes'),('moment_comments'),('moment_covers'),('outbox_events') \
         ) t(name) \
         WHERE has_table_privilege('syncwave_social_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_social_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_social_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_social_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_social_runtime', t.name, 'TRUNCATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(runtime_dml_grants, 8);
    let indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes WHERE schemaname = 'public' \
         AND indexname IN ( \
           'moments_author_timeline_idx','moment_likes_moment_timeline_idx', \
           'moment_comments_roots_idx','moment_comments_replies_idx', \
           'moment_comments_recent_idx','outbox_social_pending_idx', \
           'outbox_social_aggregate_idx' \
         )",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(indexes, 7);
    let migrator_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_social_migrator', 'public', 'CREATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(migrator_can_create);
    pool.close().await;
}

#[tokio::test]
async fn fresh_social_database_migrates_and_runtime_cannot_ddl() {
    let migrate_url = required("SYNCWAVE_TEST_SOCIAL_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "fresh").await;
    let migrator = connect(migrator_url.as_str()).await;
    let schema_migrator = sqlx::migrate!("./migrations");
    schema_migrator.run(&migrator).await.expect("fresh migrate");
    schema_migrator
        .run(&migrator)
        .await
        .expect("fresh repeat migrate is a no-op");
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&migrator)
        .await
        .unwrap();
    let runtime_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_social_runtime', 'public', 'CREATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let runtime = connect(fresh_runtime_url.as_str()).await;
    let mut runtime_tx = runtime.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO moments (id, author_id, client_moment_id, request_hash, content, visibility) \
         VALUES (9001, 301, 'fresh-runtime', sha256('x'), '', 'private')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime DML grant on a fresh database");
    runtime_tx.rollback().await.unwrap();
    let runtime_ddl = sqlx::query("CREATE TABLE fresh_runtime_should_not_exist (id int)")
        .execute(&runtime)
        .await;
    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
    assert_eq!(applied, 1);
    assert!(!runtime_can_create);
    assert!(runtime_ddl.is_err(), "runtime must not create tables");
}

#[tokio::test]
async fn failed_social_migration_rolls_back_and_can_be_retried() {
    let migrate_url = required("SYNCWAVE_TEST_SOCIAL_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, _runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "retry").await;
    let migrator = connect(migrator_url.as_str()).await;
    sqlx::query("CREATE TABLE conflicting_moments (id int)")
        .execute(&migrator)
        .await
        .expect("preparing conflicting table as migrator");
    // Rename to the name used by the migration so the first migration fails.
    sqlx::query("ALTER TABLE conflicting_moments RENAME TO moments")
        .execute(&migrator)
        .await
        .unwrap();
    let migrator_handle = sqlx::migrate!("./migrations");
    let first = migrator_handle.run(&migrator).await;
    assert!(first.is_err(), "conflicting schema must fail the migration");
    let applied_after_failure: i64 =
        sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
            .fetch_one(&migrator)
            .await
            .unwrap();
    assert_eq!(
        applied_after_failure, 0,
        "failed migration is not recorded as applied"
    );
    sqlx::query("DROP TABLE moments")
        .execute(&migrator)
        .await
        .expect("remove conflicting table");
    migrator_handle
        .run(&migrator)
        .await
        .expect("migration retries successfully after the conflict is removed");
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}
