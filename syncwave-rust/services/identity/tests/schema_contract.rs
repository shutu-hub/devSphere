use sqlx::{postgres::PgPoolOptions, Postgres, Transaction};
use std::time::Duration;
use syncwave_platform::id::SnowflakeId;

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

async fn expect_fail(tx: &mut Transaction<'_, Postgres>, sql: &str) {
    sqlx::query("SAVEPOINT p1_negative")
        .execute(&mut **tx)
        .await
        .expect("savepoint");
    let result = sqlx::query(sql).execute(&mut **tx).await;
    assert!(result.is_err(), "expected constraint failure: {sql}");
    sqlx::query("ROLLBACK TO SAVEPOINT p1_negative")
        .execute(&mut **tx)
        .await
        .expect("rollback savepoint");
    sqlx::query("RELEASE SAVEPOINT p1_negative")
        .execute(&mut **tx)
        .await
        .expect("release savepoint");
}

#[tokio::test]
async fn identity_schema_constraints_and_role_isolation() {
    let runtime_url = required("SYNCWAVE_TEST_IDENTITY_POSTGRES_URL");
    let runtime = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&runtime_url)
        .await
        .expect("runtime connects");

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema='public' AND table_name IN ('users','user_credentials','devices','sessions') \
         ORDER BY table_name",
    )
    .fetch_all(&runtime)
    .await
    .unwrap();
    assert_eq!(
        tables,
        vec!["devices", "sessions", "user_credentials", "users"]
    );
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(
        identity,
        (
            "syncwave_identity_runtime".to_string(),
            "syncwave_identity".to_string()
        )
    );
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        foreign_keys, 0,
        "identity schema must not contain foreign keys"
    );

    let id_columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT table_name::text, column_name::text, data_type::text \
         FROM information_schema.columns \
         WHERE table_schema='public' \
           AND table_name IN ('users','user_credentials','devices','sessions') \
           AND column_name IN ('id','user_id','device_id') \
         ORDER BY table_name, column_name",
    )
    .fetch_all(&runtime)
    .await
    .unwrap();
    assert_eq!(
        id_columns,
        vec![
            (
                "devices".to_string(),
                "id".to_string(),
                "bigint".to_string()
            ),
            (
                "devices".to_string(),
                "user_id".to_string(),
                "bigint".to_string()
            ),
            (
                "sessions".to_string(),
                "device_id".to_string(),
                "bigint".to_string()
            ),
            (
                "sessions".to_string(),
                "id".to_string(),
                "bigint".to_string()
            ),
            (
                "sessions".to_string(),
                "user_id".to_string(),
                "bigint".to_string()
            ),
            (
                "user_credentials".to_string(),
                "user_id".to_string(),
                "bigint".to_string()
            ),
            ("users".to_string(), "id".to_string(), "bigint".to_string()),
        ]
    );
    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema='public' \
           AND table_name IN ('users','user_credentials','devices','sessions') \
           AND data_type='uuid'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        uuid_columns, 0,
        "identity schema must not contain UUID columns"
    );

    let mut tx = runtime.begin().await.unwrap();
    let valid_user_id = SnowflakeId::from_raw(1_000_000_000_000_001_001).unwrap();
    sqlx::query(
        "INSERT INTO users (id, username, display_name) VALUES ($1, 'p1_identity_ok', 'P1')",
    )
    .bind(valid_user_id)
    .execute(&mut *tx)
    .await
    .expect("valid user");
    let stored_user_id: SnowflakeId = sqlx::query_scalar("SELECT id FROM users WHERE id = $1")
        .bind(valid_user_id)
        .fetch_one(&mut *tx)
        .await
        .expect("snowflake id roundtrip");
    assert_eq!(stored_user_id, valid_user_id);
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name) \
         VALUES ('00000000-0000-0000-0000-000000001999', 'p1_identity_uuid', 'P1')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name) \
         VALUES ('1000000000000001002', 'P1UPPER', 'P1')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name) \
         VALUES ('1000000000000001003', 'ab', 'P1')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name) \
         VALUES ('1000000000000001004', 'p1_identity_ok', 'P1')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name) \
         VALUES ('1000000000000001005', 'p1_empty_name', '')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name, bio) \
         VALUES ('1000000000000001006', 'p1_long_bio', 'P1', repeat('x', 281))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO users (id, username, display_name, avatar_url) \
         VALUES ('1000000000000001007', 'p1_long_avatar', 'P1', repeat('x', 513))",
    )
    .await;

    sqlx::query(
        "INSERT INTO user_credentials (user_id, password_hash) \
         VALUES ('1000000000000001001', '$argon2id$v=19$m=65536,t=3,p=1$c29tZXNhbHQ$c29tZWhhc2g')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid credential");
    expect_fail(
        &mut tx,
        "INSERT INTO user_credentials (user_id, password_hash) \
         VALUES ('1000000000000001002', 'short')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_credentials (user_id) \
         VALUES ('1000000000000001003')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_credentials (user_id, password_hash, password_algorithm) \
         VALUES ('1000000000000001001', '$2b$12$abcdefghijklmnopqrstuv', 'bcrypt')",
    )
    .await;
    sqlx::query(
        "INSERT INTO devices (id, user_id, name, platform) \
         VALUES ('1000000000000002001', '1000000000000001001', 'P1 desktop', 'windows')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid device");
    expect_fail(
        &mut tx,
        "INSERT INTO devices (id, user_id, name) \
         VALUES ('1000000000000002002', '1000000000000001001', repeat('x', 81))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO devices (id, user_id, platform) \
         VALUES ('1000000000000002003', '1000000000000001001', repeat('x', 33))",
    )
    .await;
    sqlx::query(
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ('1000000000000003001', \
                 '1000000000000001001', \
                 '1000000000000002001', \
                 decode(repeat('aa', 32), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 now() + interval '15 minutes', now() + interval '30 days')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid session");
    expect_fail(
        &mut tx,
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ('1000000000000003002', \
                 '1000000000000001001', \
                 '1000000000000002001', \
                 decode(repeat('aa', 31), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 now() + interval '15 minutes', now() + interval '30 days')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, previous_refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ('1000000000000003003', \
                 '1000000000000001001', \
                 '1000000000000002001', \
                 decode(repeat('aa', 32), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 decode(repeat('cc', 16), 'hex'), \
                 now() + interval '15 minutes', now() + interval '30 days')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ('1000000000000003004', \
                 '1000000000000001001', \
                 '1000000000000002001', \
                 decode(repeat('aa', 32), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 now() - interval '1 minute', now() + interval '30 days')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          access_expires_at, refresh_expires_at) \
         VALUES ('1000000000000003005', \
                 '1000000000000001001', \
                 '1000000000000002001', \
                 decode(repeat('aa', 32), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 now() + interval '2 days', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO sessions \
         (id, user_id, device_id, access_token_hash, refresh_token_hash, \
          refresh_generation, access_expires_at, refresh_expires_at) \
         VALUES ('1000000000000003006', \
                 '1000000000000001001', \
                 '1000000000000002001', \
                 decode(repeat('aa', 32), 'hex'), decode(repeat('bb', 32), 'hex'), \
                 -1, now() + interval '15 minutes', now() + interval '30 days')",
    )
    .await;
    tx.rollback().await.unwrap();

    let ddl = sqlx::query("CREATE TABLE p1_identity_should_not_exist (id int)")
        .execute(&runtime)
        .await;
    assert!(ddl.is_err(), "runtime must not create tables");
    let cross_url = runtime_url.replacen("/syncwave_identity", "/syncwave_collaboration", 1);
    assert_ne!(cross_url, runtime_url);
    let cross = tokio::time::timeout(
        Duration::from_secs(5),
        PgPoolOptions::new().max_connections(1).connect(&cross_url),
    )
    .await;
    assert!(
        matches!(cross, Ok(Err(_)) | Err(_)),
        "identity runtime must not connect to collaboration database"
    );
    runtime.close().await;
}
