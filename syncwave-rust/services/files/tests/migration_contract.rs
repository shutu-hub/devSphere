#![cfg(feature = "integration")]

use sqlx::{postgres::PgPoolOptions, PgPool};
use std::time::Duration;
use syncwave_platform::id::random_correlation_id;
use url::Url;

const MIGRATION_0001: &str = include_str!("../migrations/0001_init_files.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_moment_purposes.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_object_upload_sessions.sql");

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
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
    let name = format!("syncwave_files_{tag}_{}", &random_correlation_id()[..12]);
    let admin = connect(admin_base.as_str()).await;
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .expect("create temp database");
    sqlx::query(&format!(
        "GRANT CONNECT ON DATABASE {name} TO syncwave_files_migrator, syncwave_files_runtime"
    ))
    .execute(&admin)
    .await
    .expect("grant temp connect");
    let mut fresh_admin = admin_base.clone();
    fresh_admin.set_path(&format!("/{name}"));
    let fresh_admin_pool = connect(fresh_admin.as_str()).await;
    for sql in [
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        "GRANT USAGE, CREATE ON SCHEMA public TO syncwave_files_migrator",
        "GRANT USAGE ON SCHEMA public TO syncwave_files_runtime",
    ] {
        sqlx::query(sql)
            .execute(&fresh_admin_pool)
            .await
            .expect("prepare temp schema privileges");
    }
    fresh_admin_pool.close().await;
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

async fn apply_batch(pool: &PgPool, sql: &str) {
    let mut tx = pool.begin().await.expect("begin migration batch");
    sqlx::raw_sql(sql)
        .execute(&mut *tx)
        .await
        .expect("migration batch applies");
    tx.commit().await.expect("commit migration batch");
}

async fn assert_upload_session_0003_schema(pool: &PgPool) {
    let columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'file_upload_sessions' \
           AND column_name IN ('upload_id','file_id','owner_id','purpose','mode', \
                               'idempotency_key','request_fingerprint','storage_upload_id', \
                               'declared_size','part_size','part_count','state', \
                               'expires_at','created_at','updated_at')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(columns, 15, "0003 upload session columns");

    let required_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'file_upload_sessions' \
           AND is_nullable = 'NO' \
           AND column_name IN ('upload_id','file_id','owner_id','purpose','mode', \
                               'idempotency_key','request_fingerprint','declared_size', \
                               'state','expires_at','created_at','updated_at')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(required_columns, 12, "0003 required upload session columns");

    let defaults: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'file_upload_sessions' \
           AND ((column_name IN ('created_at','updated_at') \
                 AND data_type = 'timestamp with time zone' \
                 AND is_nullable = 'NO' AND column_default = 'now()') \
             OR (column_name = 'storage_upload_id' AND data_type = 'text' \
                 AND is_nullable = 'YES' AND column_default IS NULL) \
             OR (column_name = 'part_size' AND data_type = 'bigint' \
                 AND is_nullable = 'YES' AND column_default IS NULL) \
             OR (column_name = 'part_count' AND data_type = 'integer' \
                 AND is_nullable = 'YES' AND column_default IS NULL))",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(defaults, 5, "0003 upload session defaults and nullability");

    let checks: Vec<String> = sqlx::query_scalar(
        "SELECT conname::text FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'file_upload_sessions'::regclass AND contype = 'c' \
         ORDER BY conname",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        checks,
        vec![
            "file_upload_sessions_idempotency_len",
            "file_upload_sessions_ids_positive",
            "file_upload_sessions_mode_valid",
            "file_upload_sessions_part_mode",
            "file_upload_sessions_purpose_valid",
            "file_upload_sessions_request_fingerprint_format",
            "file_upload_sessions_size_positive",
            "file_upload_sessions_state_valid",
            "file_upload_sessions_storage_mode",
        ]
    );

    let unique_constraints: Vec<String> = sqlx::query_scalar(
        "SELECT conname::text FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'file_upload_sessions'::regclass AND contype = 'u' \
         ORDER BY conname",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        unique_constraints,
        vec![
            "file_upload_sessions_file_unique",
            "file_upload_sessions_owner_key",
        ]
    );

    let primary_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'file_upload_sessions'::regclass AND contype = 'p'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(primary_keys, 1, "0003 upload session primary key");

    let gc_index: String = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'file_upload_sessions_gc_idx'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(gc_index.contains("(state, expires_at, upload_id)"));

    let runtime_dml: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'SELECT') \
           AND has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'INSERT') \
           AND has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'UPDATE') \
           AND has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'DELETE') \
           AND NOT has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'TRUNCATE') \
           AND NOT has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'REFERENCES') \
           AND NOT has_table_privilege('syncwave_files_runtime', 'file_upload_sessions', 'TRIGGER')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(runtime_dml, "runtime gets DML only on upload sessions");
}

#[tokio::test]
async fn files_migration_applies_and_repeats_with_migrator_role() {
    let url = required("SYNCWAVE_TEST_FILES_MIGRATE_POSTGRES_URL");
    let pool = connect(&url).await;
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        identity,
        (
            "syncwave_files_migrator".to_string(),
            "syncwave_files".to_string()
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
    assert_eq!(
        applied,
        vec![(1, true), (2, true), (3, true), (4, true), (5, true)]
    );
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
            "file_references",
            "file_upload_sessions",
            "files",
            "sticker_pack_items",
            "sticker_packs"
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
        "SELECT count(*) FROM (VALUES ('files'),('file_references'),('file_upload_sessions')) t(name) \
         WHERE has_table_privilege('syncwave_files_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_files_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_files_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_files_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_files_runtime', t.name, 'TRUNCATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(runtime_dml_grants, 3);
    let indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes WHERE schemaname = 'public' \
         AND indexname IN ('files_gc_idx','file_references_scope_idx', \
                           'file_references_reserved_idx','file_upload_sessions_gc_idx')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(indexes, 4);
    assert_upload_session_0003_schema(&pool).await;
    let migrator_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_files_migrator', 'public', 'CREATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        migrator_can_create,
        "migrator must be able to create schema objects"
    );
    pool.close().await;
}

#[tokio::test]
async fn fresh_database_migrates_with_runtime_and_migrator_roles() {
    let migrate_url = required("SYNCWAVE_TEST_FILES_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_FILES_POSTGRES_URL");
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
    assert_upload_session_0003_schema(&migrator).await;

    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&migrator)
        .await
        .unwrap();
    let business_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let runtime_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_files_runtime', 'public', 'CREATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();

    let runtime = connect(fresh_runtime_url.as_str()).await;
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&runtime)
        .await
        .unwrap();
    let mut runtime_tx = runtime.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9001, 301, 'message', 'uploading', 'x')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime DML grant on a fresh database");
    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9001, 9001, 301, 'message', 'multipart', 'fresh-1', repeat('a', 64), \
                 'minio-fresh', 10485760, 5242880, 2, 'open', now() + interval '24 hours')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime DML grant on upload sessions in a fresh database");
    runtime_tx.rollback().await.unwrap();
    let runtime_ddl = sqlx::query("CREATE TABLE fresh_runtime_should_not_exist (id int)")
        .execute(&runtime)
        .await;

    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;

    assert_eq!(
        applied, 5,
        "fresh files database applied all five migrations"
    );
    assert_eq!(business_tables, 5);
    assert_eq!(foreign_keys, 0);
    assert!(!runtime_can_create, "runtime must not have schema CREATE");
    assert_eq!(
        identity,
        ("syncwave_files_runtime".to_string(), name.clone())
    );
    assert!(runtime_ddl.is_err(), "runtime must not create tables");
}

#[tokio::test]
async fn files_0003_upgrade_preserves_uploading_ready_rows_and_references() {
    let migrate_url = required("SYNCWAVE_TEST_FILES_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_FILES_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "upgrade").await;
    let migrator = connect(migrator_url.as_str()).await;

    apply_batch(&migrator, MIGRATION_0001).await;
    apply_batch(&migrator, MIGRATION_0002).await;
    apply_batch(
        &migrator,
        "INSERT INTO files (id, owner_id, purpose, state, name, content_type, size) \
           VALUES (9101, 301, 'message', 'uploading', 'legacy-uploading', NULL, 0), \
                  (9102, 302, 'moment', 'ready', 'legacy-moment', 'video/mp4', 100); \
         INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
           VALUES (9102, 'message', 8001, 7001, 1), \
                  (9102, 'moment', 8801, NULL, 1);",
    )
    .await;

    let files_before: Vec<(i64, String, String, Option<String>, i64)> =
        sqlx::query_as("SELECT id, state, name, content_type, size FROM files ORDER BY id")
            .fetch_all(&migrator)
            .await
            .unwrap();
    let references_before: Vec<(i64, String, i64, Option<i64>, i64)> = sqlx::query_as(
        "SELECT file_id, ref_type, ref_id, scope_id, ref_version \
         FROM file_references ORDER BY file_id, ref_type, ref_id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();

    apply_batch(&migrator, MIGRATION_0003).await;

    let files_after: Vec<(i64, String, String, Option<String>, i64)> =
        sqlx::query_as("SELECT id, state, name, content_type, size FROM files ORDER BY id")
            .fetch_all(&migrator)
            .await
            .unwrap();
    let references_after: Vec<(i64, String, i64, Option<i64>, i64)> = sqlx::query_as(
        "SELECT file_id, ref_type, ref_id, scope_id, ref_version \
         FROM file_references ORDER BY file_id, ref_type, ref_id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    assert_eq!(files_before, files_after, "0003 preserves file rows");
    assert_eq!(
        references_before, references_after,
        "0003 preserves file reference rows"
    );

    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM file_upload_sessions")
        .fetch_one(&migrator)
        .await
        .unwrap();
    assert_eq!(sessions, 0, "0003 does not backfill upload sessions");
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(foreign_keys, 0);
    assert_upload_session_0003_schema(&migrator).await;

    let mut repeated_tx = migrator.begin().await.unwrap();
    let repeated = sqlx::raw_sql(MIGRATION_0003)
        .execute(&mut *repeated_tx)
        .await;
    assert!(repeated.is_err(), "0003 is a one-time forward migration");
    repeated_tx.rollback().await.unwrap();

    let runtime = connect(fresh_runtime_url.as_str()).await;
    let mut runtime_tx = runtime.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9201, 9101, 301, 'message', 'multipart', 'upgrade-1', repeat('b', 64), \
                 'minio-upgrade', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime inserts upload session after upgrade");
    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9202, 990001, 301, 'message', 'multipart', 'upgrade-orphan', repeat('c', 64), \
                 'minio-orphan', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("no FK blocks an orphan upload session row");
    runtime_tx.rollback().await.unwrap();

    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}
