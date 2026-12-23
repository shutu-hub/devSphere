#![cfg(feature = "integration")]

use sqlx::{postgres::PgPoolOptions, PgPool, Postgres, Transaction};
use std::time::Duration;
use syncwave_platform::id::random_correlation_id;
use url::Url;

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
    let name = format!(
        "syncwave_notifications_{tag}_{}",
        &random_correlation_id()[..12]
    );
    let admin = connect(admin_base.as_str()).await;
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .expect("create temp database");
    sqlx::query(&format!(
        "GRANT CONNECT ON DATABASE {name} TO syncwave_notifications_migrator, \
         syncwave_notifications_runtime"
    ))
    .execute(&admin)
    .await
    .expect("grant temp connect");
    let mut fresh_admin = admin_base.clone();
    fresh_admin.set_path(&format!("/{name}"));
    let fresh_admin_pool = connect(fresh_admin.as_str()).await;
    for sql in [
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        "GRANT USAGE, CREATE ON SCHEMA public TO syncwave_notifications_migrator",
        "GRANT USAGE ON SCHEMA public TO syncwave_notifications_runtime",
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

async fn expect_fail(tx: &mut Transaction<'_, Postgres>, sql: &str) {
    sqlx::query("SAVEPOINT notifications_negative")
        .execute(&mut **tx)
        .await
        .expect("savepoint");
    let result = sqlx::query(sql).execute(&mut **tx).await;
    assert!(result.is_err(), "expected constraint failure: {sql}");
    sqlx::query("ROLLBACK TO SAVEPOINT notifications_negative")
        .execute(&mut **tx)
        .await
        .expect("rollback savepoint");
    sqlx::query("RELEASE SAVEPOINT notifications_negative")
        .execute(&mut **tx)
        .await
        .expect("release savepoint");
}

#[tokio::test]
async fn notifications_migrations_apply_repeat_and_create_final_schema() {
    let migrate_url = required("SYNCWAVE_TEST_NOTIFICATIONS_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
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
            "notification_attempts",
            "notification_dead_letters",
            "notification_fanouts",
            "notification_intents",
            "notification_tasks",
            "push_device_states",
            "push_tokens",
        ]
    );

    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(
        foreign_keys, 0,
        "notifications schema must not use foreign keys"
    );

    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(
        uuid_columns, 0,
        "notifications schema must not use UUID columns"
    );

    let triggers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_trigger t \
         JOIN pg_class c ON c.oid = t.tgrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' AND NOT t.tgisinternal",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(triggers, 0, "notifications schema must not use triggers");

    let expected_columns = [
        (
            "push_tokens",
            "token_id:bigint,user_id:bigint,device_id:bigint,session_id:bigint,platform:text,provider:text,token:text,token_hash:bytea,state:text,created_at:timestamp with time zone,updated_at:timestamp with time zone",
        ),
        (
            "push_device_states",
            "user_id:bigint,device_id:bigint,session_id:bigint,platform:text,badge_count:integer,updated_at:timestamp with time zone",
        ),
        (
            "notification_intents",
            "intent_id:bigint,message_id:bigint,room_id:bigint,room_seq:bigint,sender_id:bigint,target_user_id:bigint,target_platforms:text[],payload_version:integer,received_at:timestamp with time zone,state:text,created_at:timestamp with time zone,shard:integer,offline_push:jsonb",
        ),
        (
            "notification_tasks",
            "task_id:bigint,intent_id:bigint,token_id:bigint,provider:text,target_user_id:bigint,session_id:bigint,platform:text,message_id:bigint,room_id:bigint,room_seq:bigint,state:text,attempts:integer,available_at:timestamp with time zone,lease_until:timestamp with time zone,lease_owner:text,last_error_code:text,created_at:timestamp with time zone,updated_at:timestamp with time zone,finished_at:timestamp with time zone",
        ),
        (
            "notification_attempts",
            "attempt_id:bigint,task_id:bigint,attempt_number:integer,provider:text,started_at:timestamp with time zone,finished_at:timestamp with time zone,result_class:text,provider_code:text,error_code:text,provider_message_id:text",
        ),
        (
            "notification_dead_letters",
            "dlq_id:bigint,source_type:text,source_id:bigint,reason_code:text,payload_snapshot:jsonb,state:text,created_at:timestamp with time zone,replay_count:integer",
        ),
        (
            "notification_fanouts",
            "message_id:bigint,event_id:bigint,source_fingerprint:bytea,room_id:bigint,room_seq:bigint,sender_id:bigint,room_acl_version:bigint,shard:integer,created_at:timestamp with time zone,started_at:timestamp with time zone,available_at:timestamp with time zone,after_user_id:bigint,generation:bigint,failures:integer,targets:integer,state:text,offline_push:jsonb,last_error_code:text",
        ),
    ];
    for (table, expected) in expected_columns {
        let columns: String = sqlx::query_scalar(
            "SELECT string_agg(attname || ':' || format_type(atttypid, atttypmod), ',' ORDER BY attnum) \
             FROM pg_attribute WHERE attrelid = $1::regclass AND attnum > 0 AND NOT attisdropped",
        )
        .bind(table)
        .fetch_one(&migrator)
        .await
        .unwrap();
        assert_eq!(columns, expected, "columns for {table}");
    }

    let expected_constraints = [
        "push_tokens_pkey",
        "push_tokens_ids_positive",
        "push_tokens_platform_len",
        "push_tokens_provider_check",
        "push_tokens_provider_platform_check",
        "push_tokens_token_len",
        "push_tokens_token_no_control",
        "push_tokens_token_hash_len",
        "push_tokens_state_check",
        "push_device_states_pkey",
        "push_device_states_ids_positive",
        "push_device_states_platform_len",
        "push_device_states_badge_check",
        "notification_intents_pkey",
        "notification_intents_ids_positive",
        "notification_intents_payload_version_positive",
        "notification_intents_platforms_check",
        "notification_intents_state_check",
        "notification_intents_message_target_key",
        "notification_intents_shard_range",
        "notification_intents_offline_push_object",
        "notification_tasks_pkey",
        "notification_tasks_ids_positive",
        "notification_tasks_provider_check",
        "notification_tasks_provider_platform_check",
        "notification_tasks_state_check",
        "notification_tasks_attempts_nonnegative",
        "notification_tasks_lease_owner_len",
        "notification_tasks_last_error_code_len",
        "notification_tasks_intent_token_key",
        "notification_attempts_pkey",
        "notification_attempts_ids_positive",
        "notification_attempts_number_positive",
        "notification_attempts_provider_check",
        "notification_attempts_result_class_check",
        "notification_attempts_provider_code_len",
        "notification_attempts_error_code_len",
        "notification_attempts_provider_message_id_len",
        "notification_attempts_task_number_key",
        "notification_dead_letters_pkey",
        "notification_dead_letters_ids_positive",
        "notification_dead_letters_source_type_check",
        "notification_dead_letters_reason_code_len",
        "notification_dead_letters_payload_object",
        "notification_dead_letters_state_check",
        "notification_dead_letters_replay_count_nonnegative",
    ];
    let constraints: Vec<String> = sqlx::query_scalar(
        "SELECT conname::text FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype IN ('p', 'u', 'c') \
         ORDER BY conname",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    for expected in expected_constraints {
        assert!(
            constraints.iter().any(|name| name == expected),
            "missing constraint {expected}"
        );
    }

    let index_names: Vec<String> = sqlx::query_scalar(
        "SELECT indexname::text FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = ANY($1::text[]) ORDER BY indexname",
    )
    .bind(vec![
        "push_tokens_active_session_idx",
        "push_tokens_active_token_idx",
        "push_tokens_user_state_idx",
        "notification_intents_state_idx",
        "notification_intents_received_shard_idx",
        "notification_tasks_claim_idx",
        "notification_tasks_cleanup_idx",
        "notification_tasks_lease_idx",
        "notification_dead_letters_state_idx",
        "notification_fanouts_pending_idx",
    ])
    .fetch_all(&migrator)
    .await
    .unwrap();
    assert_eq!(
        index_names.len(),
        10,
        "all named notifications indexes exist"
    );
    for index in [
        "push_tokens_active_session_idx",
        "push_tokens_active_token_idx",
    ] {
        let definition: String = sqlx::query_scalar(
            "SELECT indexdef::text FROM pg_indexes WHERE schemaname = 'public' AND indexname = $1",
        )
        .bind(index)
        .fetch_one(&migrator)
        .await
        .unwrap();
        assert!(
            definition.contains("UNIQUE INDEX") && definition.contains("WHERE (state = 'active'"),
            "partial unique index {index}: {definition}"
        );
    }

    // The temp database runtime role has DML but no ownership/DDL.
    let runtime = connect(fresh_runtime_url.as_str()).await;
    let runtime_identity: (String, String) =
        sqlx::query_as("SELECT current_user, current_database()")
            .fetch_one(&runtime)
            .await
            .unwrap();
    assert_eq!(
        runtime_identity,
        ("syncwave_notifications_runtime".to_string(), name.clone())
    );
    assert!(
        sqlx::query("CREATE TABLE notifications_runtime_must_not_create (id integer)")
            .execute(&runtime)
            .await
            .is_err(),
        "runtime role must not own tables or create DDL"
    );
    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}

#[tokio::test]
async fn notifications_runtime_role_dml_defaults_and_negative_constraints() {
    let runtime_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
    let runtime = connect(&runtime_url).await;
    let (current_user, current_database): (String, String) =
        sqlx::query_as("SELECT current_user, current_database()")
            .fetch_one(&runtime)
            .await
            .unwrap();
    assert_eq!(current_user, "syncwave_notifications_runtime");
    assert_eq!(current_database, "syncwave_notifications");

    let runtime_dml_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' \
           AND c.relname IN ('push_tokens', 'push_device_states', 'notification_intents', \
                             'notification_tasks', 'notification_attempts', \
                             'notification_dead_letters') \
           AND has_table_privilege(c.oid, 'SELECT') \
           AND has_table_privilege(c.oid, 'INSERT') \
           AND has_table_privilege(c.oid, 'UPDATE') \
           AND has_table_privilege(c.oid, 'DELETE')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(runtime_dml_tables, 6);
    let runtime_truncate_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' \
           AND c.relname IN ('push_tokens', 'push_device_states', 'notification_intents', \
                             'notification_tasks', 'notification_attempts', \
                             'notification_dead_letters') \
           AND has_table_privilege(current_user, c.oid, 'TRUNCATE')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(runtime_truncate_tables, 0);
    assert!(
        sqlx::query("CREATE TABLE notifications_runtime_must_not_create (id integer)")
            .execute(&runtime)
            .await
            .is_err(),
        "runtime role must not create DDL"
    );

    let mut tx = runtime.begin().await.expect("runtime transaction");
    sqlx::query(
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash) \
         VALUES (9001, 1, 1, 1, 'ios', 'fcm', 'token-9001', decode(repeat('01', 32), 'hex'))",
    )
    .execute(&mut *tx)
    .await
    .expect("insert push token");
    sqlx::query(
        "INSERT INTO push_device_states (user_id, device_id, session_id, platform, badge_count) \
         VALUES (1, 1, 1, 'ios', 7)",
    )
    .execute(&mut *tx)
    .await
    .expect("insert device state");
    sqlx::query(
        "INSERT INTO notification_intents (intent_id, message_id, room_id, room_seq, \
            sender_id, target_user_id, target_platforms, payload_version, received_at) \
         VALUES (9001, 100, 200, 1, 300, 400, ARRAY['ios', 'android']::text[], 1, now())",
    )
    .execute(&mut *tx)
    .await
    .expect("insert intent");
    sqlx::query(
        "INSERT INTO notification_tasks (task_id, intent_id, token_id, provider, \
            target_user_id, session_id, platform, message_id, room_id, room_seq) \
         VALUES (9001, 9001, 9001, 'fcm', 400, 1, 'ios', 100, 200, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("insert task");
    sqlx::query(
        "INSERT INTO notification_attempts (attempt_id, task_id, attempt_number, provider, \
            started_at, finished_at, result_class) \
         VALUES (9001, 9001, 1, 'fcm', now(), now(), 'success')",
    )
    .execute(&mut *tx)
    .await
    .expect("insert attempt");
    sqlx::query(
        "INSERT INTO notification_dead_letters (dlq_id, source_type, source_id, reason_code, \
            payload_snapshot) \
         VALUES (9001, 'task', 9001, 'test_reason', '{\"task_id\":\"9001\"}'::jsonb)",
    )
    .execute(&mut *tx)
    .await
    .expect("insert dead letter");

    expect_fail(
        &mut tx,
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash) \
         VALUES (9002, 1, 1, 1, 'ios', 'fcm', 'token-9002', decode(repeat('02', 32), 'hex'))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash) \
         VALUES (9003, 1, 1, 2, 'ios', 'fcm', 'token-9003', decode(repeat('01', 32), 'hex'))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash) \
         VALUES (9004, 1, 1, 3, 'ios', 'getui', 'token-9004', decode(repeat('03', 32), 'hex'))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash, state) \
         VALUES (9005, 1, 1, 4, 'ios', 'fcm', 'token-9005', decode(repeat('04', 32), 'hex'), 'paused')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash) \
         VALUES (9006, 1, 1, 5, 'ios', 'fcm', 'token-9006', decode(repeat('05', 31), 'hex'))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO push_device_states (user_id, device_id, session_id, platform, badge_count) \
         VALUES (2, 2, 2, 'ios', 1000001)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_intents (intent_id, message_id, room_id, room_seq, \
            sender_id, target_user_id, target_platforms, payload_version, received_at) \
         VALUES (9002, 100, 200, 1, 300, 400, ARRAY['ios']::text[], 1, now())",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_intents (intent_id, message_id, room_id, room_seq, \
            sender_id, target_user_id, target_platforms, payload_version, received_at) \
         VALUES (9003, 101, 200, 1, 300, 401, ARRAY[]::text[], 1, now())",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_intents (intent_id, message_id, room_id, room_seq, \
            sender_id, target_user_id, target_platforms, payload_version, received_at, state) \
         VALUES (9004, 102, 200, 1, 300, 402, ARRAY['ios']::text[], 1, now(), 'unknown')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_intents (intent_id, message_id, room_id, room_seq, \
            sender_id, target_user_id, target_platforms, payload_version, received_at) \
         VALUES (9005, 103, 200, 1, 300, 403, ARRAY['ios', NULL]::text[], 1, now())",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_tasks (task_id, intent_id, token_id, provider, \
            target_user_id, session_id, platform, message_id, room_id, room_seq) \
         VALUES (9002, 9001, 9001, 'fcm', 400, 1, 'ios', 100, 200, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_tasks (task_id, intent_id, token_id, provider, \
            target_user_id, session_id, platform, message_id, room_id, room_seq, state) \
         VALUES (9003, 9999, 9999, 'fcm', 400, 1, 'ios', 100, 200, 1, 'paused')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_attempts (attempt_id, task_id, attempt_number, provider, \
            started_at, finished_at, result_class) \
         VALUES (9002, 9001, 1, 'fcm', now(), now(), 'success')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_attempts (attempt_id, task_id, attempt_number, provider, \
            started_at, finished_at, result_class) \
         VALUES (9003, 9001, 2, 'fcm', now(), now(), 'maybe')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO notification_dead_letters (dlq_id, source_type, source_id, reason_code, \
            payload_snapshot) \
         VALUES (9002, 'task', 9001, 'test_reason', '[]'::jsonb)",
    )
    .await;

    // Active-token uniqueness is partial: after revocation the same session can
    // receive a new active token.
    sqlx::query("UPDATE push_tokens SET state = 'revoked' WHERE token_id = 9001")
        .execute(&mut *tx)
        .await
        .expect("revoke token");
    sqlx::query(
        "INSERT INTO push_tokens (token_id, user_id, device_id, session_id, platform, \
            provider, token, token_hash) \
         VALUES (9006, 1, 1, 1, 'ios', 'fcm', 'token-9006', decode(repeat('06', 32), 'hex'))",
    )
    .execute(&mut *tx)
    .await
    .expect("new active token after revocation");

    tx.rollback().await.expect("rollback runtime probe");
    runtime.close().await;
}
