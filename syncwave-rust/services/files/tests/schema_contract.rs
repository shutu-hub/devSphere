#![cfg(feature = "integration")]

use sqlx::{postgres::PgPoolOptions, Postgres, Transaction};
use std::time::Duration;

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

async fn expect_fail(tx: &mut Transaction<'_, Postgres>, sql: &str) {
    sqlx::query("SAVEPOINT files_negative")
        .execute(&mut **tx)
        .await
        .expect("savepoint");
    let result = sqlx::query(sql).execute(&mut **tx).await;
    assert!(result.is_err(), "expected constraint failure: {sql}");
    sqlx::query("ROLLBACK TO SAVEPOINT files_negative")
        .execute(&mut **tx)
        .await
        .expect("rollback savepoint");
    sqlx::query("RELEASE SAVEPOINT files_negative")
        .execute(&mut **tx)
        .await
        .expect("release savepoint");
}

#[tokio::test]
async fn files_schema_constraints_indexes_and_role_isolation() {
    let runtime_url = required("SYNCWAVE_TEST_FILES_POSTGRES_URL");
    let runtime = PgPoolOptions::new()
        .max_connections(3)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&runtime_url)
        .await
        .expect("files runtime connects");
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(
        identity,
        (
            "syncwave_files_runtime".to_string(),
            "syncwave_files".to_string()
        )
    );

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = 'public' \
           AND table_name IN ('files','file_references','file_upload_sessions','sticker_packs','sticker_pack_items') \
         ORDER BY table_name",
    )
    .fetch_all(&runtime)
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

    let business_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        business_tables, 5,
        "files database owns only file, upload, reference, and catalog data"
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
        "files schema must not contain foreign keys"
    );

    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        uuid_columns, 0,
        "files schema must not contain UUID columns"
    );

    let triggers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_trigger t \
         JOIN pg_class c ON c.oid = t.tgrelid \
         JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' AND NOT t.tgisinternal \
           AND c.relname IN ('files','file_references','file_upload_sessions','sticker_packs','sticker_pack_items')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(triggers, 0, "files schema must not use triggers");

    let bigint_id_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'bigint' \
           AND ((table_name = 'files' AND column_name IN ('id','owner_id')) \
             OR (table_name = 'file_references' AND column_name IN ('file_id','ref_id','scope_id')) \
             OR (table_name = 'file_upload_sessions' \
                 AND column_name IN ('upload_id','file_id','owner_id','declared_size','part_size')) \
             OR (table_name = 'sticker_packs' AND column_name = 'id') \
             OR (table_name = 'sticker_pack_items' AND column_name IN ('pack_id','file_id')))",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(bigint_id_columns, 13);
    let non_bigint_id_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type <> 'bigint' \
           AND ((table_name = 'files' AND column_name IN ('id','owner_id')) \
             OR (table_name = 'file_references' AND column_name IN ('file_id','ref_id','scope_id')) \
             OR (table_name = 'file_upload_sessions' \
                 AND column_name IN ('upload_id','file_id','owner_id','declared_size','part_size')) \
             OR (table_name = 'sticker_packs' AND column_name = 'id') \
             OR (table_name = 'sticker_pack_items' AND column_name IN ('pack_id','file_id')))",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(non_bigint_id_columns, 0);

    let constraints: Vec<String> = sqlx::query_scalar(
        "SELECT conname::text FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'c' \
           AND conrelid IN ('files'::regclass, 'file_references'::regclass, \
                            'file_upload_sessions'::regclass) \
         ORDER BY conname",
    )
    .fetch_all(&runtime)
    .await
    .unwrap();
    assert_eq!(
        constraints,
        vec![
            "file_references_ids_positive",
            "file_references_scope_rule",
            "file_references_type_valid",
            "file_references_version_positive",
            "file_upload_sessions_idempotency_len",
            "file_upload_sessions_ids_positive",
            "file_upload_sessions_mode_valid",
            "file_upload_sessions_part_mode",
            "file_upload_sessions_purpose_valid",
            "file_upload_sessions_request_fingerprint_format",
            "file_upload_sessions_size_positive",
            "file_upload_sessions_state_valid",
            "file_upload_sessions_storage_mode",
            "files_dimensions_pair",
            "files_dimensions_positive",
            "files_duration_positive",
            "files_name_len",
            "files_owner_positive",
            "files_purpose_valid",
            "files_ready_has_type",
            "files_ready_image_dims",
            "files_ready_positive_size",
            "files_size_nonnegative",
            "files_state_valid",
        ]
    );

    let index_defs: Vec<(String, String)> = sqlx::query_as(
        "SELECT indexname::text, indexdef FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname IN \
           ('files_gc_idx','file_references_scope_idx','file_references_reserved_idx', \
            'files_pkey','file_references_pkey','file_upload_sessions_gc_idx', \
            'file_upload_sessions_pkey','file_upload_sessions_owner_key', \
            'file_upload_sessions_file_unique') ORDER BY indexname",
    )
    .fetch_all(&runtime)
    .await
    .unwrap();
    let by_name: std::collections::BTreeMap<String, String> = index_defs.into_iter().collect();
    assert!(by_name["files_gc_idx"].contains("(state, updated_at, id)"));
    assert!(by_name["file_references_scope_idx"].contains("(scope_id, file_id)"));
    assert!(by_name["file_references_scope_idx"].contains("WHERE (scope_id IS NOT NULL)"));
    assert!(by_name["file_references_reserved_idx"].contains("(created_at, file_id)"));
    assert!(by_name["file_references_reserved_idx"].contains("WHERE (confirmed_at IS NULL)"));
    assert!(by_name["file_upload_sessions_gc_idx"].contains("(state, expires_at, upload_id)"));
    assert!(by_name["file_upload_sessions_owner_key"].contains("UNIQUE"));
    assert!(by_name["file_upload_sessions_owner_key"].contains("(owner_id, idempotency_key)"));
    assert!(by_name["file_upload_sessions_file_unique"].contains("UNIQUE"));
    assert!(by_name["file_upload_sessions_file_unique"].contains("(file_id)"));
    assert!(by_name.contains_key("file_upload_sessions_pkey"));
    assert!(by_name.contains_key("files_pkey"));
    assert!(by_name.contains_key("file_references_pkey"));

    let runtime_dml_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (VALUES ('files'),('file_references'),('file_upload_sessions')) t(name) \
         WHERE has_table_privilege('syncwave_files_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_files_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_files_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_files_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_files_runtime', t.name, 'TRUNCATE') \
           AND NOT has_table_privilege('syncwave_files_runtime', t.name, 'REFERENCES') \
           AND NOT has_table_privilege('syncwave_files_runtime', t.name, 'TRIGGER')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(runtime_dml_grants, 3);
    let catalog_grants: (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT has_table_privilege(current_user,'sticker_packs','INSERT'), \
           has_column_privilege(current_user,'sticker_packs','published_at','UPDATE'), \
           has_column_privilege(current_user,'sticker_packs','title','UPDATE'), \
           has_table_privilege(current_user,'sticker_pack_items','DELETE')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(catalog_grants, (true, true, false, false));
    let runtime_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_files_runtime', 'public', 'CREATE')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert!(!runtime_can_create, "runtime must not have schema CREATE");

    let mut tx = runtime.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9001, 301, 'message', 'uploading', 'x')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid uploading file");
    sqlx::query(
        "UPDATE files SET content_type = 'image/png', size = 10, width = 10, height = 10, \
         state = 'ready', has_thumbnail = true WHERE id = 9001",
    )
    .execute(&mut *tx)
    .await
    .expect("valid ready image update");
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9002, 301, 'avatar', 'uploading', 'x')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9003, 301, 'message', 'available', 'x')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9004, 0, 'message', 'uploading', 'x')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9005, 301, 'message', 'uploading', '')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9006, 301, 'message', 'uploading', repeat('x', 201))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name, size) \
         VALUES (9007, 301, 'message', 'uploading', 'x', -1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, name, state, content_type, size) \
         VALUES (9008, 301, 'message', 'x', 'ready', 'application/octet-stream', 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, name, state, size) \
         VALUES (9009, 301, 'message', 'x', 'ready', 10)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name, width) \
         VALUES (9010, 301, 'message', 'uploading', 'x', 10)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name, width, height, content_type, size) \
         VALUES (9011, 301, 'message', 'uploading', 'x', 0, 10, 'image/png', 10)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, name, state, content_type, size) \
         VALUES (9012, 301, 'message', 'x', 'ready', 'image/png', 10)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9001, 301, 'message', 'uploading', 'duplicate')",
    )
    .await;
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, name, state, content_type, size, width, height) \
         VALUES (9013, 301, 'message', 'x', 'ready', 'image/png', 10, 10, 10)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid ready image");

    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9501, 9001, 301, 'message', 'multipart', 'upload-opaque-1', repeat('a', 64), \
                 'minio-upload-1', 10485760, 5242880, 2, 'open', now() + interval '24 hours')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid multipart upload session");
    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9502, 9013, 301, 'message', 'form', 'upload-opaque-2', repeat('b', 64), \
                 NULL, 10, NULL, NULL, 'open', now() + interval '24 hours')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid form upload session");
    sqlx::query(
        "INSERT INTO files (id, owner_id, purpose, state, name) \
         VALUES (9014, 301, 'message', 'uploading', 'x')",
    )
    .execute(&mut *tx)
    .await
    .expect("upload session duplicate fixture file");
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9503, 9014, 301, 'message', 'multipart', 'upload-opaque-1', repeat('c', 64), \
                 'minio-upload-2', 10, 5, 2, 'open', now() + interval '24 hours')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9504, 9013, 301, 'message', 'form', 'upload-opaque-3', repeat('d', 64), \
                 NULL, 10, NULL, NULL, 'open', now() + interval '24 hours')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9505, 9901, 301, 'avatar', 'multipart', 'neg-purpose', repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9506, 9901, 301, 'message', 'chunk', 'neg-mode', repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9507, 9901, 301, 'message', 'multipart', 'neg-state', repeat('e', 64), \
                 'minio', 10, 5, 2, 'ready', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9508, 9901, 301, 'message', 'multipart', 'neg-size', repeat('e', 64), \
                 'minio', 0, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9509, 9901, 301, 'message', 'multipart', '', repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9510, 9901, 301, 'message', 'multipart', repeat('k', 65), repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9511, 9901, 301, 'message', 'multipart', 'neg-fingerprint', repeat('A', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9512, 9901, 301, 'message', 'multipart', 'neg-no-storage', repeat('e', 64), \
                 NULL, 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9513, 9901, 301, 'message', 'multipart', 'neg-no-part', repeat('e', 64), \
                 'minio', 10, NULL, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9514, 9901, 301, 'message', 'form', 'neg-form-storage', repeat('e', 64), \
                 'minio', 10, NULL, NULL, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9515, 9901, 301, 'message', 'form', 'neg-form-part', repeat('e', 64), \
                 NULL, 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (0, 9901, 301, 'message', 'multipart', 'neg-id', repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9516, 9901, 0, 'message', 'multipart', 'neg-owner', repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9517, 0, 301, 'message', 'multipart', 'neg-file', repeat('e', 64), \
                 'minio', 10, 5, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9518, 9901, 301, 'message', 'multipart', 'neg-part-zero', repeat('e', 64), \
                 'minio', 10, 0, 2, 'open', now() + interval '1 hour')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9519, 9901, 301, 'message', 'multipart', 'neg-count-zero', repeat('e', 64), \
                 'minio', 10, 5, 0, 'open', now() + interval '1 hour')",
    )
    .await;
    sqlx::query(
        "UPDATE file_upload_sessions SET state = 'completed', updated_at = now() \
         WHERE upload_id = 9501",
    )
    .execute(&mut *tx)
    .await
    .expect("runtime updates upload session state");
    sqlx::query(
        "INSERT INTO file_upload_sessions \
         (upload_id, file_id, owner_id, purpose, mode, idempotency_key, request_fingerprint, \
          storage_upload_id, declared_size, part_size, part_count, state, expires_at) \
         VALUES (9599, 999999, 301, 'message', 'form', 'orphan-session', repeat('f', 64), \
                 NULL, 10, NULL, NULL, 'open', now() + interval '1 hour')",
    )
    .execute(&mut *tx)
    .await
    .expect("no FK blocks an orphan upload session row");
    sqlx::query("DELETE FROM file_upload_sessions WHERE upload_id = 9599")
        .execute(&mut *tx)
        .await
        .expect("runtime deletes upload session");

    sqlx::query(
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'message', 8001, 7001, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid message reference");
    sqlx::query(
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'room_avatar', 7002, 7002, 2)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid room_avatar reference with room scope");
    sqlx::query(
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'sticker_favorite', 4001, NULL, 3)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid sticker_favorite reference without scope");
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'message', 8001, 7001, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'attachment', 8002, 7001, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'message', 0, 7001, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'message', 8003, 7001, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'message', 8004, NULL, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'room_avatar', 8005, NULL, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (9001, 'sticker_favorite', 8006, 7001, 1)",
    )
    .await;
    // No foreign key: an orphan reference row would be accepted by the schema;
    // integrity is owned by service transactions/reconciliation. Prove FK=0.
    sqlx::query(
        "INSERT INTO file_references (file_id, ref_type, ref_id, scope_id, ref_version) \
         VALUES (999999, 'message', 8007, 7001, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("no FK blocks orphan reference row");
    sqlx::query("UPDATE files SET updated_at = now() WHERE id = 9001")
        .execute(&mut *tx)
        .await
        .expect("runtime update allowed");
    sqlx::query("DELETE FROM file_references WHERE file_id = 999999")
        .execute(&mut *tx)
        .await
        .expect("runtime delete allowed");
    tx.rollback().await.unwrap();

    let ddl = sqlx::query("CREATE TABLE files_runtime_should_not_exist (id int)")
        .execute(&runtime)
        .await;
    assert!(ddl.is_err(), "runtime must not create tables");
    let truncate = sqlx::query("TRUNCATE files").execute(&runtime).await;
    assert!(truncate.is_err(), "runtime must not truncate files");
    let truncate_sessions = sqlx::query("TRUNCATE file_upload_sessions")
        .execute(&runtime)
        .await;
    assert!(
        truncate_sessions.is_err(),
        "runtime must not truncate upload sessions"
    );

    let cross_url = runtime_url.replacen("/syncwave_files", "/syncwave_identity", 1);
    assert_ne!(cross_url, runtime_url);
    let cross = tokio::time::timeout(
        Duration::from_secs(5),
        PgPoolOptions::new().max_connections(1).connect(&cross_url),
    )
    .await;
    assert!(
        matches!(cross, Ok(Err(_)) | Err(_)),
        "files runtime must not connect to identity database"
    );
    runtime.close().await;
}
