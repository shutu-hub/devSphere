use sqlx::{postgres::PgPoolOptions, PgPool, Postgres, Transaction};
use std::time::Duration;
use syncwave_platform::id::random_correlation_id;
use url::Url;

const MIGRATION_0001: &str = include_str!("../migrations/0001_identity_init.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_remove_foreign_keys.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_openim_identity_settings.sql");

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct LegacyUserRow {
    id: i64,
    username: String,
    display_name: String,
    bio: String,
    avatar_url: Option<String>,
    created_at: String,
    updated_at: String,
}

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
    let name = format!("syncwave_identity_{tag}_{}", &random_correlation_id()[..12]);
    let admin = connect(admin_base.as_str()).await;
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .expect("create temp database");
    sqlx::query(&format!(
        "GRANT CONNECT ON DATABASE {name} TO syncwave_identity_migrator, \
         syncwave_identity_runtime"
    ))
    .execute(&admin)
    .await
    .expect("grant temp connect");
    let mut fresh_admin = admin_base.clone();
    fresh_admin.set_path(&format!("/{name}"));
    let fresh_admin_pool = connect(fresh_admin.as_str()).await;
    for sql in [
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        "GRANT USAGE, CREATE ON SCHEMA public TO syncwave_identity_migrator",
        "GRANT USAGE ON SCHEMA public TO syncwave_identity_runtime",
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

async fn expect_fail(tx: &mut Transaction<'_, Postgres>, sql: &str) {
    sqlx::query("SAVEPOINT p4_identity_negative")
        .execute(&mut **tx)
        .await
        .expect("savepoint");
    let result = sqlx::query(sql).execute(&mut **tx).await;
    assert!(result.is_err(), "expected constraint failure: {sql}");
    sqlx::query("ROLLBACK TO SAVEPOINT p4_identity_negative")
        .execute(&mut **tx)
        .await
        .expect("rollback savepoint");
    sqlx::query("RELEASE SAVEPOINT p4_identity_negative")
        .execute(&mut **tx)
        .await
        .expect("release savepoint");
}

#[tokio::test]
async fn identity_migrations_apply_repeat_and_create_openim_identity_schema() {
    let migrate_url = required("SYNCWAVE_TEST_IDENTITY_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_IDENTITY_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "fresh").await;
    let migrator = connect(migrator_url.as_str()).await;
    let schema_migrator = sqlx::migrate!("./migrations");
    schema_migrator.run(&migrator).await.expect("fresh migrate");
    schema_migrator
        .run(&migrator)
        .await
        .expect("repeat migrate is a no-op");

    let applied: Vec<(i64, bool)> =
        sqlx::query_as("SELECT version, success FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&migrator)
            .await
            .unwrap();
    assert_eq!(applied, vec![(1, true), (2, true), (3, true)]);

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations' ORDER BY table_name",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    assert_eq!(
        tables,
        vec![
            "devices",
            "sessions",
            "user_client_configs",
            "user_commands",
            "user_credentials",
            "users"
        ]
    );

    let new_user_columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT column_name::text, data_type::text, is_nullable::text \
         FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'users' \
           AND column_name IN ('ex', 'global_recv_msg_opt', 'app_manager_level') \
         ORDER BY column_name",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    assert_eq!(
        new_user_columns,
        vec![
            (
                "app_manager_level".to_string(),
                "smallint".to_string(),
                "NO".to_string()
            ),
            ("ex".to_string(), "text".to_string(), "NO".to_string()),
            (
                "global_recv_msg_opt".to_string(),
                "smallint".to_string(),
                "NO".to_string()
            ),
        ]
    );

    let new_constraints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND conname IN ( \
           'users_ex_len', 'users_global_recv_msg_opt_check', \
           'users_app_manager_level_check', 'user_commands_type_nonnegative', \
           'user_commands_uuid_format', 'user_commands_value_len', \
           'user_commands_ex_len', 'user_client_configs_key_format', \
           'user_client_configs_value_len')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(new_constraints, 9);

    let new_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' \
           AND indexname IN ('users_display_name_prefix_idx', 'users_app_manager_level_idx')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(new_indexes, 2);

    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(
        foreign_keys, 0,
        "identity schema must not contain foreign keys"
    );
    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(uuid_columns, 0);

    let runtime_dml_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (VALUES ('user_commands'), ('user_client_configs')) t(name) \
         WHERE has_table_privilege('syncwave_identity_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_identity_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_identity_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_identity_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_identity_runtime', t.name, 'TRUNCATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(runtime_dml_grants, 2);

    let migrator_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_identity_migrator', 'public', 'CREATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert!(
        migrator_can_create,
        "migrator must be able to create schema objects"
    );

    let runtime = connect(fresh_runtime_url.as_str()).await;
    let runtime_identity: (String, String) =
        sqlx::query_as("SELECT current_user, current_database()")
            .fetch_one(&runtime)
            .await
            .unwrap();
    assert_eq!(
        runtime_identity,
        ("syncwave_identity_runtime".to_string(), name.clone())
    );
    let runtime_can_create: bool =
        sqlx::query_scalar("SELECT has_schema_privilege(current_user, 'public', 'CREATE')")
            .fetch_one(&runtime)
            .await
            .unwrap();
    assert!(!runtime_can_create, "runtime must not have schema CREATE");

    let mut runtime_tx = runtime.begin().await.unwrap();
    let user_id = 1_000_000_000_000_001_001_i64;
    sqlx::query(
        "INSERT INTO users (id, username, display_name) \
         VALUES ($1, 'p4_schema_user', 'P4')",
    )
    .bind(user_id)
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime inserts a user with new defaults");
    let defaults: (String, i16, i16) = sqlx::query_as(
        "SELECT ex, global_recv_msg_opt, app_manager_level \
         FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_one(&mut *runtime_tx)
    .await
    .expect("read new user defaults");
    assert_eq!(defaults, (String::new(), 0, 0));
    sqlx::query(
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES ($1, 1, 'p4.command', 'value', 'ex')",
    )
    .bind(user_id)
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime inserts user command");
    sqlx::query(
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES ($1, 'p4.key', 'value')",
    )
    .bind(user_id)
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime inserts client config");
    runtime_tx.rollback().await.unwrap();

    let ddl = sqlx::query("CREATE TABLE p4_identity_runtime_should_not_exist (id int)")
        .execute(&runtime)
        .await;
    assert!(ddl.is_err(), "runtime must not create tables");

    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}

#[tokio::test]
async fn identity_0003_upgrades_legacy_identity_rows_without_rewriting_them() {
    let migrate_url = required("SYNCWAVE_TEST_IDENTITY_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_IDENTITY_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, _fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "upgrade").await;
    let migrator = connect(migrator_url.as_str()).await;
    apply_batch(&migrator, MIGRATION_0001).await;
    apply_batch(&migrator, MIGRATION_0002).await;

    for sql in [
        "INSERT INTO users (id, username, display_name, bio, avatar_url) \
         VALUES (1000000000000001101, 'p4_legacy_one', 'Legacy One', 'bio one', \
                 'https://example.test/one.png')",
        "INSERT INTO users (id, username, display_name, bio) \
         VALUES (1000000000000001102, 'p4_legacy_two', 'Legacy Two', '')",
        "INSERT INTO user_credentials (user_id, password_hash) \
         VALUES (1000000000000001101, \
                 '$argon2id$v=19$m=65536,t=3,p=1$c29tZXNhbHQ$c29tZWhhc2g')",
        "INSERT INTO devices (id, user_id, name, platform) \
         VALUES (1000000000000002101, 1000000000000001101, 'Legacy Desktop', 'win32')",
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES (1000000000000003101, 1000000000000001101, 1000000000000002101, \
                 decode(repeat('aa', 32), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 now() + interval '15 minutes', now() + interval '30 days')",
    ] {
        sqlx::query(sql)
            .execute(&migrator)
            .await
            .expect("legacy identity fixture applies");
    }

    let before_counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users), (SELECT count(*) FROM user_credentials), \
         (SELECT count(*) FROM devices), (SELECT count(*) FROM sessions)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let before_users: Vec<LegacyUserRow> = sqlx::query_as(
        "SELECT id, username, display_name, bio, avatar_url, \
         created_at::text AS created_at, updated_at::text AS updated_at \
         FROM users ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let before_sessions: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "SELECT id, user_id, device_id, encode(access_token_hash, 'hex') \
         FROM sessions ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();

    apply_batch(&migrator, MIGRATION_0003).await;

    let after_counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users), (SELECT count(*) FROM user_credentials), \
         (SELECT count(*) FROM devices), (SELECT count(*) FROM sessions)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let after_users: Vec<LegacyUserRow> = sqlx::query_as(
        "SELECT id, username, display_name, bio, avatar_url, \
         created_at::text AS created_at, updated_at::text AS updated_at \
         FROM users ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let after_sessions: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "SELECT id, user_id, device_id, encode(access_token_hash, 'hex') \
         FROM sessions ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let new_defaults: Vec<(i64, String, i16, i16)> = sqlx::query_as(
        "SELECT id, ex, global_recv_msg_opt, app_manager_level \
         FROM users ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations' ORDER BY table_name",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();

    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;

    assert_eq!(before_counts, after_counts, "migration must preserve data");
    assert_eq!(
        before_users, after_users,
        "migration must not rewrite existing profile fields"
    );
    assert_eq!(
        before_sessions, after_sessions,
        "migration must not rewrite sessions"
    );
    assert_eq!(
        new_defaults,
        vec![
            (1_000_000_000_000_001_101_i64, String::new(), 0, 0),
            (1_000_000_000_000_001_102_i64, String::new(), 0, 0),
        ]
    );
    assert_eq!(
        tables,
        vec![
            "devices",
            "sessions",
            "user_client_configs",
            "user_commands",
            "user_credentials",
            "users"
        ]
    );
    assert_eq!(foreign_keys, 0);
}

#[tokio::test]
async fn identity_0003_constraints_reject_invalid_rows_without_partial_writes() {
    let migrate_url = required("SYNCWAVE_TEST_IDENTITY_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_IDENTITY_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "constraints").await;
    let migrator = connect(migrator_url.as_str()).await;
    sqlx::migrate!("./migrations")
        .run(&migrator)
        .await
        .expect("migrate constraints database");
    let runtime = connect(fresh_runtime_url.as_str()).await;
    let encoding: String = sqlx::query_scalar("SHOW server_encoding")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(encoding, "UTF8");

    let mut tx = runtime.begin().await.unwrap();
    for sql in [
        "INSERT INTO users (id, username, display_name, ex) \
         VALUES (1000000000000001201, 'p4_ex_bytes', 'P4', repeat('é', 2049))",
        "INSERT INTO users (id, username, display_name, global_recv_msg_opt) \
         VALUES (1000000000000001202, 'p4_recv_neg', 'P4', -1)",
        "INSERT INTO users (id, username, display_name, global_recv_msg_opt) \
         VALUES (1000000000000001203, 'p4_recv_high', 'P4', 3)",
        "INSERT INTO users (id, username, display_name, app_manager_level) \
         VALUES (1000000000000001204, 'p4_level_neg', 'P4', -1)",
        "INSERT INTO users (id, username, display_name, app_manager_level) \
         VALUES (1000000000000001205, 'p4_level_high', 'P4', 5)",
        "INSERT INTO users (id, username, display_name, ex) \
         VALUES (1000000000000001206, 'p4_ex_ascii_long', 'P4', repeat('x', 4097))",
    ] {
        expect_fail(&mut tx, sql).await;
    }

    sqlx::query(
        "INSERT INTO users \
         (id, username, display_name, ex, global_recv_msg_opt, app_manager_level) \
         VALUES (1000000000000001209, 'p4_max_user', 'P4', repeat('é', 2048), 2, 4)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid profile boundary row");
    let max_user_id = 1_000_000_000_000_001_209_i64;

    for sql in [
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, -1, 'p4.cmd.neg', '', '')",
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, 1, '', '', '')",
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, 1, repeat('a', 65), '', '')",
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, 1, 'bad$uuid', '', '')",
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, 1, 'p4.cmd.value', repeat('é', 2049), '')",
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, 1, 'p4.cmd.ex', '', repeat('x', 4097))",
    ] {
        expect_fail(&mut tx, sql).await;
    }
    sqlx::query(
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES ($1, 0, 'p4.cmd.zero', '', '')",
    )
    .bind(max_user_id)
    .execute(&mut *tx)
    .await
    .expect("valid command lower boundary");
    sqlx::query(
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES ($1, 2147483647, repeat('u', 64), repeat('é', 2048), repeat('x', 4096))",
    )
    .bind(max_user_id)
    .execute(&mut *tx)
    .await
    .expect("valid command upper boundary");
    expect_fail(
        &mut tx,
        "INSERT INTO user_commands (user_id, command_type, command_uuid, value, ex) \
         VALUES (1000000000000001209, 0, 'p4.cmd.zero', 'changed', '')",
    )
    .await;

    for sql in [
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES (1000000000000001209, '', '')",
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES (1000000000000001209, repeat('k', 129), '')",
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES (1000000000000001209, 'bad key', '')",
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES (1000000000000001209, 'p4.cfg.value', repeat('é', 2049))",
    ] {
        expect_fail(&mut tx, sql).await;
    }
    sqlx::query(
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES ($1, repeat('k', 128), repeat('é', 2048))",
    )
    .bind(max_user_id)
    .execute(&mut *tx)
    .await
    .expect("valid client-config boundary row");
    expect_fail(
        &mut tx,
        "INSERT INTO user_client_configs (user_id, config_key, config_value) \
         VALUES (1000000000000001209, repeat('k', 128), 'changed')",
    )
    .await;

    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM users WHERE id = 1000000000000001209), \
         (SELECT count(*) FROM user_commands WHERE user_id = 1000000000000001209), \
         (SELECT count(*) FROM user_client_configs WHERE user_id = 1000000000000001209)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(counts, (1, 2, 1));
    tx.rollback().await.unwrap();

    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}
