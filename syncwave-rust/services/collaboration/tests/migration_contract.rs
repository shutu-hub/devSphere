use serde_json::json;
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::time::Duration;
use syncwave_platform::id::random_correlation_id;
use url::Url;

const MIGRATION_0001: &str = include_str!("../migrations/0001_collaboration_init.sql");
const MIGRATION_0002: &str = include_str!("../migrations/0002_remove_foreign_keys.sql");
const MIGRATION_0003: &str = include_str!("../migrations/0003_contacts_and_blocks.sql");
const MIGRATION_0004: &str = include_str!("../migrations/0004_group_management.sql");
const MIGRATION_0005: &str = include_str!("../migrations/0005_conversation_pin.sql");
const MIGRATION_0006: &str = include_str!("../migrations/0006_room_avatar.sql");
const MIGRATION_0007: &str = include_str!("../migrations/0007_sticker_favorites.sql");
const MIGRATION_0008: &str = include_str!("../migrations/0008_message_metadata.sql");
const MIGRATION_0009: &str = include_str!("../migrations/0009_relationship_changes.sql");
const MIGRATION_0010: &str = include_str!("../migrations/0010_group_management.sql");
const MIGRATION_0011: &str = include_str!("../migrations/0011_conversation_settings.sql");
const MIGRATION_0012: &str = include_str!("../migrations/0012_message_search_worker.sql");
const MIGRATION_0013: &str = include_str!("../migrations/0013_message_search_grams.sql");

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct MessageMetadataRow {
    sender_platform: String,
    options: serde_json::Value,
    at_user_id_list: Vec<i64>,
    at_all: bool,
    attached_info: String,
    ex: String,
    offline_push_info: Option<serde_json::Value>,
    client_format_version: i32,
    request_fingerprint_version: i32,
}

type LegacyGroupRoomDefaults = (
    String,
    String,
    i16,
    i16,
    i16,
    i16,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<i64>,
);

type LegacyGroupMemberMetadata = (String, Option<i64>, Option<i64>, String, String);

type LegacyConversationMemberDefaults = (
    i16,
    String,
    bool,
    String,
    bool,
    i32,
    Option<chrono::DateTime<chrono::Utc>>,
    i64,
    bool,
    i64,
);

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

async fn apply_batch(pool: &PgPool, sql: &str) {
    let mut tx = pool.begin().await.expect("begin migration batch");
    sqlx::raw_sql(sql)
        .execute(&mut *tx)
        .await
        .expect("migration batch applies");
    tx.commit().await.expect("commit migration batch");
}

async fn expect_fail(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, sql: &str) {
    sqlx::query("SAVEPOINT migration_negative")
        .execute(&mut **tx)
        .await
        .expect("savepoint");
    let result = sqlx::query(sql).execute(&mut **tx).await;
    assert!(result.is_err(), "expected constraint failure: {sql}");
    sqlx::query("ROLLBACK TO SAVEPOINT migration_negative")
        .execute(&mut **tx)
        .await
        .expect("rollback savepoint");
    sqlx::query("RELEASE SAVEPOINT migration_negative")
        .execute(&mut **tx)
        .await
        .expect("release savepoint");
}

async fn assert_conversation_0011_schema(pool: &PgPool) {
    let columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'room_members' \
           AND column_name IN ('recv_msg_opt','attached_info','is_private_chat','ex', \
                               'is_msg_destruct','msg_destruct_time', \
                               'latest_msg_destruct_time','min_seq','hidden', \
                               'hidden_through_seq')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(columns, 10, "0011 conversation member columns");

    let defaults: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'room_members' \
           AND ((column_name = 'recv_msg_opt' AND data_type = 'smallint' \
                 AND is_nullable = 'NO' AND column_default = '0') \
             OR (column_name = 'attached_info' AND data_type = 'text' \
                 AND is_nullable = 'NO' AND column_default = '''''::text') \
             OR (column_name = 'is_private_chat' AND data_type = 'boolean' \
                 AND is_nullable = 'NO' AND column_default = 'false') \
             OR (column_name = 'ex' AND data_type = 'text' \
                 AND is_nullable = 'NO' AND column_default = '''''::text') \
             OR (column_name = 'is_msg_destruct' AND data_type = 'boolean' \
                 AND is_nullable = 'NO' AND column_default = 'false') \
             OR (column_name = 'msg_destruct_time' AND data_type = 'integer' \
                 AND is_nullable = 'NO' AND column_default = '0') \
             OR (column_name = 'latest_msg_destruct_time' \
                 AND data_type = 'timestamp with time zone' \
                 AND is_nullable = 'YES' AND column_default IS NULL) \
             OR (column_name = 'min_seq' AND data_type = 'bigint' \
                 AND is_nullable = 'NO' AND column_default = '0') \
             OR (column_name = 'hidden' AND data_type = 'boolean' \
                 AND is_nullable = 'NO' AND column_default = 'false') \
             OR (column_name = 'hidden_through_seq' AND data_type = 'bigint' \
                 AND is_nullable = 'NO' AND column_default = '0'))",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(defaults, 10, "0011 conversation member defaults");

    let checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'room_members'::regclass AND contype = 'c' \
           AND conname IN ('room_members_recv_msg_opt_range', \
                           'room_members_attached_info_size', \
                           'room_members_ex_size', \
                           'room_members_msg_destruct_time_range', \
                           'room_members_msg_destruct_enabled_window', \
                           'room_members_min_seq_nonnegative', \
                           'room_members_hidden_through_seq_nonnegative', \
                           'room_members_last_read_seq_at_least_min_seq')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(checks, 8, "0011 conversation member CHECK constraints");

    let event_check: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conname = 'user_control_events_type'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(
        event_check.contains("'conversation.changed'"),
        "0011 must add conversation.changed to user_control_events: {event_check}"
    );

    let column_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM unnest(ARRAY[ \
             'recv_msg_opt','attached_info','is_private_chat','ex', \
             'is_msg_destruct','msg_destruct_time','latest_msg_destruct_time', \
             'min_seq','hidden','hidden_through_seq' \
         ]) AS c(column_name) \
         WHERE has_column_privilege('syncwave_collaboration_runtime', \
                                    'room_members', c.column_name, 'SELECT') \
           AND has_column_privilege('syncwave_collaboration_runtime', \
                                    'room_members', c.column_name, 'INSERT') \
           AND has_column_privilege('syncwave_collaboration_runtime', \
                                    'room_members', c.column_name, 'UPDATE')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(column_grants, 10, "runtime column grants for 0011");

    let active_pair: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'room_members_active_pair' \
           AND indexdef ILIKE 'CREATE UNIQUE INDEX%'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        active_pair, 1,
        "active member pair uniqueness remains enforced"
    );
}

async fn assert_message_search_0012_schema(pool: &PgPool) {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'message_search_tasks' \
           AND column_name IN ('attempts', 'available_at', 'last_error_code', 'updated_at') \
         ORDER BY column_name",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        columns,
        vec!["attempts", "available_at", "last_error_code", "updated_at"],
        "0012 search-task retry columns"
    );
    let checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'c' \
           AND conname IN ('message_search_tasks_attempts_nonnegative', \
                           'message_search_tasks_error_code_len')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(checks, 2, "0012 search-task retry checks");
    let index: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'message_search_tasks_available_idx'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(index, 1, "0012 search-task available index");
}

async fn assert_message_search_0013_grams_schema(pool: &PgPool) {
    let functions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
         WHERE n.nspname = 'public' \
           AND p.proname IN ('syncwave_search_fold', 'syncwave_search_document_grams', \
                             'syncwave_search_query_grams') \
           AND p.provolatile = 'i' AND p.proisstrict AND p.proparallel = 's'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(functions, 3, "0013 search helper functions");

    let index: String = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'message_search_documents_grams_idx'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(
        index.contains("USING gin"),
        "0013 must use a GIN index: {index}"
    );
    assert!(
        index.contains("syncwave_search_document_grams(content)"),
        "0013 GIN expression must be the folded document gram function: {index}"
    );

    let runtime_execute: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
         WHERE n.nspname = 'public' \
           AND p.proname IN ('syncwave_search_fold', 'syncwave_search_document_grams', \
                             'syncwave_search_query_grams') \
           AND has_function_privilege('syncwave_collaboration_runtime', p.oid, 'EXECUTE')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(runtime_execute, 3, "0013 runtime function grants");
    let public_execute: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
         WHERE n.nspname = 'public' \
           AND p.proname IN ('syncwave_search_fold', 'syncwave_search_document_grams', \
                             'syncwave_search_query_grams') \
           AND has_function_privilege('public', p.oid, 'EXECUTE')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        public_execute, 0,
        "0013 helper functions must not be public"
    );

    let folded: String = sqlx::query_scalar("SELECT public.syncwave_search_fold('Straße ẞ ΟΣ')")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(folded, "strasse ss οσ", "0013 folded text");
    let short_match: bool = sqlx::query_scalar(
        "SELECT public.syncwave_search_document_grams('AßB') @> \
                public.syncwave_search_query_grams('ß')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(short_match, "0013 short query grams must match folded text");
    let matches: bool = sqlx::query_scalar(
        "SELECT public.syncwave_search_document_grams('Hello 世界') @> \
                public.syncwave_search_query_grams('ell')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(matches);
    let misses: bool = sqlx::query_scalar(
        "SELECT public.syncwave_search_document_grams('Hello 世界') @> \
                public.syncwave_search_query_grams('zzz')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(!misses);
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
    let name = format!("syncwave_collab_{tag}_{}", &random_correlation_id()[..12]);
    let admin = connect(admin_base.as_str()).await;
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin)
        .await
        .expect("create temp database");
    sqlx::query(&format!(
        "GRANT CONNECT ON DATABASE {name} TO syncwave_collaboration_migrator, \
         syncwave_collaboration_runtime"
    ))
    .execute(&admin)
    .await
    .expect("grant temp connect");
    let mut fresh_admin = admin_base.clone();
    fresh_admin.set_path(&format!("/{name}"));
    let fresh_admin_pool = connect(fresh_admin.as_str()).await;
    for sql in [
        "REVOKE CREATE ON SCHEMA public FROM PUBLIC",
        "GRANT USAGE, CREATE ON SCHEMA public TO syncwave_collaboration_migrator",
        "GRANT USAGE ON SCHEMA public TO syncwave_collaboration_runtime",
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

#[tokio::test]
async fn collaboration_migrations_apply_and_repeat_with_migrator_role() {
    let url = required("SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL");
    let pool = connect(&url).await;
    let migrator = sqlx::migrate!("./migrations");
    migrator.run(&pool).await.expect("first migration");
    migrator.run(&pool).await.expect("repeat migration");
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' \
         AND table_name IN ('rooms','room_pairs','room_members','messages','room_events', \
                            'user_control_events','user_sync_counters','outbox_events', \
                            'friend_requests','friendships','contact_remarks','user_blocks', \
                            'user_sticker_favorites','message_search_documents', \
                            'message_search_tasks','message_stream_terminal_tasks', \
                            'relationship_versions','relationship_changes', \
                            'group_join_requests','message_user_deletions', \
                            'rtc_calls','rtc_call_members','rtc_call_commands', \
                            'rtc_media_event_receipts','rtc_user_slots', \
                            'rtc_media_node_drains','rtc_call_summaries')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tables, 27);
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(applied, 24);
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        versions,
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23, 24, 25]
    );
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        foreign_keys, 0,
        "collaboration schema must not contain foreign keys"
    );
    let orphan_violations: i64 = sqlx::query_scalar(
        "SELECT \
          (SELECT count(*) FROM room_pairs p LEFT JOIN rooms r ON r.id = p.room_id WHERE r.id IS NULL) + \
          (SELECT count(*) FROM room_members m LEFT JOIN rooms r ON r.id = m.room_id WHERE r.id IS NULL) + \
          (SELECT count(*) FROM messages m LEFT JOIN rooms r ON r.id = m.room_id WHERE r.id IS NULL) + \
          (SELECT count(*) FROM room_events e LEFT JOIN rooms r ON r.id = e.room_id WHERE r.id IS NULL) + \
          (SELECT count(*) FROM room_events e LEFT JOIN messages m ON m.id = e.message_id WHERE m.id IS NULL) + \
          (SELECT count(*) FROM room_events e JOIN messages m ON m.id = e.message_id WHERE m.room_id <> e.room_id) + \
          (SELECT count(*) FROM user_control_events e LEFT JOIN rooms r ON r.id = e.room_id WHERE r.id IS NULL) + \
          (SELECT count(*) FROM contact_remarks cr \
             LEFT JOIN friendships f \
               ON f.user_low = LEAST(cr.owner_id, cr.friend_id) \
              AND f.user_high = GREATEST(cr.owner_id, cr.friend_id) \
            WHERE f.user_low IS NULL) + \
          (SELECT count(*) FROM user_blocks b \
             JOIN friendships f \
               ON f.user_low = LEAST(b.owner_id, b.blocked_id) \
              AND f.user_high = GREATEST(b.owner_id, b.blocked_id)) + \
          (SELECT count(*) FROM user_blocks b \
             JOIN friend_requests fr \
               ON fr.status = 'pending' \
              AND LEAST(fr.requester_id, fr.target_id) = LEAST(b.owner_id, b.blocked_id) \
              AND GREATEST(fr.requester_id, fr.target_id) = GREATEST(b.owner_id, b.blocked_id))",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        orphan_violations, 0,
        "collaboration no-FK and contact relation violations"
    );
    let bigint_id_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' \
         AND table_name IN ('rooms','room_pairs','room_members','messages','room_events', \
                            'user_control_events','user_sync_counters','outbox_events', \
                            'friend_requests','friendships','contact_remarks','user_blocks', \
                            'user_sticker_favorites','relationship_versions', \
                            'relationship_changes','group_join_requests') \
         AND column_name IN ('id','created_by','room_id','user_low','user_high','user_id', \
                             'sender_id','recalled_by','message_id','aggregate_id', \
                             'requester_id','target_id','owner_id','friend_id','blocked_id', \
                             'file_id','favorite_version','announcement_updated_by', \
                             'inviter_user_id','operator_user_id','handled_by') \
         AND data_type = 'bigint'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bigint_id_columns, 41);
    let non_bigint_id_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' \
         AND table_name IN ('rooms','room_pairs','room_members','messages','room_events', \
                            'user_control_events','user_sync_counters','outbox_events', \
                            'friend_requests','friendships','contact_remarks','user_blocks', \
                            'user_sticker_favorites','relationship_versions', \
                            'relationship_changes','group_join_requests') \
         AND column_name IN ('id','created_by','room_id','user_low','user_high','user_id', \
                             'sender_id','recalled_by','message_id','aggregate_id', \
                             'requester_id','target_id','owner_id','friend_id','blocked_id', \
                             'file_id','favorite_version','announcement_updated_by', \
                             'inviter_user_id','operator_user_id','handled_by') \
         AND data_type <> 'bigint'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(non_bigint_id_columns, 0);
    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        uuid_columns, 0,
        "collaboration baseline must not contain UUID columns"
    );
    let owner_index: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'room_members_active_owner'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owner_index, 1);
    let runtime_dml_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM \
           (VALUES ('friend_requests'),('friendships'),('contact_remarks'),('user_blocks')) t(name) \
         WHERE has_table_privilege('syncwave_collaboration_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_collaboration_runtime', t.name, 'TRUNCATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(runtime_dml_grants, 4);
    let avatar_column: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'rooms' \
           AND column_name = 'avatar_file_id' AND data_type = 'bigint' \
           AND is_nullable = 'YES' AND column_default IS NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        avatar_column, 1,
        "0006 adds only nullable rooms.avatar_file_id"
    );
    let avatar_constraints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'rooms'::regclass AND contype = 'c' \
           AND conname IN ('rooms_avatar_positive', 'rooms_direct_no_avatar')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(avatar_constraints, 2);
    let avatar_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexdef ILIKE '%avatar_file_id%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(avatar_indexes, 0, "0006 adds no avatar index");
    let runtime_avatar_dml: bool = sqlx::query_scalar(
        "SELECT has_column_privilege('syncwave_collaboration_runtime', 'rooms', \
                                     'avatar_file_id', 'SELECT') \
            AND has_column_privilege('syncwave_collaboration_runtime', 'rooms', \
                                     'avatar_file_id', 'UPDATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        runtime_avatar_dml,
        "runtime table DML grant covers the new column"
    );
    let favorite_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'user_sticker_favorites'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        favorite_columns, 5,
        "favorites table has only the frozen columns"
    );
    let favorite_pk: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'user_sticker_favorites'::regclass AND contype = 'p'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(favorite_pk, 1);
    let favorite_constraints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'user_sticker_favorites'::regclass AND contype = 'c' \
           AND conname IN ('user_sticker_favorites_version_positive', \
                           'user_sticker_favorites_removed_shape')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(favorite_constraints, 2);
    let favorite_sequence: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_class c JOIN pg_sequence s ON s.seqrelid = c.oid \
         WHERE c.relname = 'user_sticker_favorite_version_seq' AND s.seqtypid = 'int8'::regtype",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(favorite_sequence, 1);
    let favorite_grants: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorites', 'SELECT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorites', 'INSERT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorites', 'UPDATE') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorites', 'DELETE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorites', 'TRUNCATE') \
            AND has_sequence_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorite_version_seq', 'USAGE') \
            AND has_sequence_privilege('syncwave_collaboration_runtime', \
                                     'user_sticker_favorite_version_seq', 'SELECT')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        favorite_grants,
        "runtime table/sequence grants for favorites"
    );
    let aggregate_detail: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND conname = 'outbox_aggregate_type'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        aggregate_detail.contains("'user'"),
        "outbox aggregate_type allows user: {aggregate_detail}"
    );
    let user_event_check: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'outbox_events'::regclass AND contype = 'c' \
           AND conname = 'outbox_user_aggregate_file_events'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(user_event_check, 1);
    let group_room_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'rooms' \
           AND column_name IN ('introduction','ex','group_type','need_verification', \
                               'look_member_info','apply_member_friend', \
                               'announcement_updated_at','announcement_updated_by')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(group_room_columns, 8);
    let group_member_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'room_members' \
           AND column_name IN ('join_source','inviter_user_id','operator_user_id', \
                               'group_nickname','member_ex','member_acl_version')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(group_member_columns, 6);
    let group_request_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'group_join_requests'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(group_request_columns, 12);
    let group_request_checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'group_join_requests'::regclass AND contype = 'c' \
           AND conname IN ( \
             'group_join_requests_status','group_join_requests_source', \
             'group_join_requests_message_len','group_join_requests_handle_message_len', \
             'group_join_requests_ex_len','group_join_requests_inviter_shape', \
             'group_join_requests_inviter_positive','group_join_requests_handler_positive', \
             'group_join_requests_resolved_shape','group_join_requests_handled_shape')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(group_request_checks, 10);
    let group_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname IN ( \
           'group_join_requests_pkey','group_join_requests_pending_user', \
           'group_join_requests_room_status_created_idx', \
           'group_join_requests_user_created_idx', \
           'group_join_requests_room_user_created_idx', \
           'group_join_requests_room_pending_idx', \
           'rooms_type_activity_idx','room_members_member_acl_version_idx')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(group_indexes, 8);
    let group_request_grants: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('syncwave_collaboration_runtime', \
                                     'group_join_requests', 'SELECT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'group_join_requests', 'INSERT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'group_join_requests', 'UPDATE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                         'group_join_requests', 'DELETE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                         'group_join_requests', 'TRUNCATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(group_request_grants, "runtime group join request grants");
    assert_conversation_0011_schema(&pool).await;
    assert_message_search_0012_schema(&pool).await;
    assert_message_search_0013_grams_schema(&pool).await;
    pool.close().await;
}

#[tokio::test]
async fn fresh_database_migrates_all_final_migrations_with_runtime_and_migrator_roles() {
    let migrate_url = required("SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL");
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
    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let owner_index: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'room_members_active_owner'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let runtime_dml_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM \
           (VALUES ('friend_requests'),('friendships'),('contact_remarks'),('user_blocks')) t(name) \
         WHERE has_table_privilege('syncwave_collaboration_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_collaboration_runtime', t.name, 'TRUNCATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    // Roles are cluster-wide; the fresh database must never grant runtime DDL.
    let runtime_can_create: bool = sqlx::query_scalar(
        "SELECT has_schema_privilege('syncwave_collaboration_runtime', 'public', 'CREATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let pin_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'room_members' \
           AND ((column_name = 'pinned' AND data_type = 'boolean' \
                 AND is_nullable = 'NO' AND column_default = 'false') \
             OR (column_name = 'preferences_version' AND data_type = 'bigint' \
                 AND is_nullable = 'NO' AND column_default = '1'))",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let pin_check: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'room_members'::regclass \
           AND conname = 'room_members_preferences_version_positive' \
           AND contype = 'c'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let runtime_pin_update: bool = sqlx::query_scalar(
        "SELECT has_column_privilege('syncwave_collaboration_runtime', 'room_members', \
                                     'pinned', 'UPDATE') \
            AND has_column_privilege('syncwave_collaboration_runtime', 'room_members', \
                                     'preferences_version', 'UPDATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let avatar_column: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'rooms' \
           AND column_name = 'avatar_file_id' AND data_type = 'bigint' \
           AND is_nullable = 'YES' AND column_default IS NULL",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let avatar_constraints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'rooms'::regclass AND contype = 'c' \
           AND conname IN ('rooms_avatar_positive', 'rooms_direct_no_avatar')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let avatar_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexdef ILIKE '%avatar_file_id%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let metadata_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'messages' \
           AND column_name IN ('sender_platform','options','at_user_id_list','at_all', \
                               'attached_info','ex','offline_push_info', \
                               'client_format_version','request_fingerprint_version')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let new_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_name IN \
           ('message_search_documents','message_search_tasks', \
            'message_stream_terminal_tasks')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let new_table_columns: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'message_search_documents'), \
           (SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'message_search_tasks'), \
           (SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'message_stream_terminal_tasks')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let new_constraints: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'c' \
           AND conname IN ( \
             'messages_sender_platform_shape','messages_options_object', \
             'messages_at_user_id_list_limit','messages_attached_info_size', \
             'messages_ex_size','messages_offline_push_info_object', \
             'messages_client_format_version_range', \
             'messages_request_fingerprint_version_positive', \
             'message_search_documents_version_positive', \
             'message_search_documents_content_type_len', \
             'message_search_documents_content_size', \
             'message_search_tasks_version_positive','message_search_tasks_operation', \
             'message_search_tasks_attempts_nonnegative', \
             'message_search_tasks_error_code_len', \
             'message_stream_terminal_tasks_client_msg_id_shape', \
             'message_stream_terminal_tasks_final_content_size', \
             'message_stream_terminal_tasks_base_version_positive', \
             'message_stream_terminal_tasks_attempts_nonnegative', \
             'message_stream_terminal_tasks_error_code_len')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let new_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname IN ( \
           'message_search_documents_room_created_idx', \
           'message_search_documents_sender_created_idx', \
           'message_search_documents_grams_idx', \
           'message_search_tasks_created_idx', \
           'message_search_tasks_available_idx', \
           'message_stream_terminal_tasks_available_idx')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let new_table_grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM \
           (VALUES ('message_search_documents'),('message_search_tasks'), \
                   ('message_stream_terminal_tasks')) t(name) \
         WHERE has_table_privilege('syncwave_collaboration_runtime', t.name, 'SELECT') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'INSERT') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'UPDATE') \
           AND has_table_privilege('syncwave_collaboration_runtime', t.name, 'DELETE') \
           AND NOT has_table_privilege('syncwave_collaboration_runtime', t.name, 'TRUNCATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let relationship_tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' \
           AND table_name IN ('relationship_versions','relationship_changes')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let relationship_columns: (i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'relationship_versions'), \
           (SELECT count(*) FROM information_schema.columns \
              WHERE table_schema = 'public' AND table_name = 'relationship_changes')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let relationship_checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'c' \
           AND conname IN ( \
             'relationship_versions_nonnegative', \
             'relationship_changes_seq_positive', \
             'relationship_changes_distinct_users', \
             'relationship_changes_relation', \
             'relationship_changes_action', \
             'relationship_changes_block_remark', \
             'relationship_changes_remark_len')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let relationship_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname IN ( \
           'relationship_changes_owner_relation_seq', \
           'friend_requests_target_created_idx', \
           'friend_requests_requester_created_idx', \
           'friendships_low_created_idx', \
           'friendships_high_created_idx', \
           'user_blocks_owner_created_idx')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let relationship_version_grants: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('syncwave_collaboration_runtime', \
                                    'relationship_versions', 'SELECT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                    'relationship_versions', 'INSERT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                    'relationship_versions', 'UPDATE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                        'relationship_versions', 'DELETE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                        'relationship_versions', 'TRUNCATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let relationship_change_grants: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('syncwave_collaboration_runtime', \
                                    'relationship_changes', 'SELECT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                    'relationship_changes', 'INSERT') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                        'relationship_changes', 'UPDATE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                        'relationship_changes', 'DELETE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                        'relationship_changes', 'TRUNCATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_room_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'rooms' \
           AND column_name IN ('introduction','ex','group_type','need_verification', \
                               'look_member_info','apply_member_friend', \
                               'announcement_updated_at','announcement_updated_by')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_member_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'room_members' \
           AND column_name IN ('join_source','inviter_user_id','operator_user_id', \
                               'group_nickname','member_ex','member_acl_version')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_request_table: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_name = 'group_join_requests'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_request_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'group_join_requests'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_room_checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'rooms'::regclass AND contype = 'c' \
           AND conname IN ( \
             'rooms_introduction_len','rooms_ex_len','rooms_group_type', \
             'rooms_need_verification','rooms_look_member_info', \
             'rooms_apply_member_friend','rooms_announcement_metadata_pair', \
             'rooms_announcement_updated_by_positive','rooms_direct_group_policy_defaults')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_member_checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'room_members'::regclass AND contype = 'c' \
           AND conname IN ( \
             'room_members_join_source','room_members_group_nickname_len', \
             'room_members_member_ex_len','room_members_member_acl_version_positive', \
             'room_members_invite_requires_inviter','room_members_inviter_source', \
             'room_members_inviter_positive','room_members_operator_positive')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_request_checks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conrelid = 'group_join_requests'::regclass AND contype = 'c' \
           AND conname IN ( \
             'group_join_requests_status','group_join_requests_source', \
             'group_join_requests_message_len','group_join_requests_handle_message_len', \
             'group_join_requests_ex_len','group_join_requests_inviter_shape', \
             'group_join_requests_inviter_positive','group_join_requests_handler_positive', \
             'group_join_requests_resolved_shape','group_join_requests_handled_shape')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_indexes: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname IN ( \
           'group_join_requests_pkey','group_join_requests_pending_user', \
           'group_join_requests_room_status_created_idx', \
           'group_join_requests_user_created_idx', \
           'group_join_requests_room_user_created_idx', \
           'group_join_requests_room_pending_idx', \
           'rooms_type_activity_idx','room_members_member_acl_version_idx')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let group_request_grants: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('syncwave_collaboration_runtime', \
                                     'group_join_requests', 'SELECT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'group_join_requests', 'INSERT') \
            AND has_table_privilege('syncwave_collaboration_runtime', \
                                     'group_join_requests', 'UPDATE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                         'group_join_requests', 'DELETE') \
            AND NOT has_table_privilege('syncwave_collaboration_runtime', \
                                         'group_join_requests', 'TRUNCATE')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();

    let runtime = connect(fresh_runtime_url.as_str()).await;
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&runtime)
        .await
        .unwrap();
    let runtime_counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM friend_requests), (SELECT count(*) FROM friendships), \
                (SELECT count(*) FROM contact_remarks), (SELECT count(*) FROM user_blocks)",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    let mut runtime_tx = runtime.begin().await.unwrap();
    sqlx::query("INSERT INTO user_blocks (owner_id, blocked_id) VALUES (9001, 9002)")
        .execute(&mut *runtime_tx)
        .await
        .expect("runtime DML grant on a fresh database");
    // 0009: owner version/change log and relationship query indexes.
    sqlx::query("INSERT INTO relationship_versions (owner_id, change_seq) VALUES (9001, 1)")
        .execute(&mut *runtime_tx)
        .await
        .expect("runtime may create a relationship version row");
    sqlx::query(
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9001, 1, 9002, 'friend', 'insert', 'buddy', now()), \
                (9002, 1, 9003, 'block', 'insert', NULL, now())",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime may append friend/block change rows");
    for invalid in [
        "INSERT INTO relationship_versions (owner_id, change_seq) VALUES (9003, -1)",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 0, 9004, 'friend', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 1, 9003, 'friend', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 1, 9004, 'friend', 'cancel', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 1, 9004, 'block', 'update', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 1, 9004, 'other', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 1, 9004, 'block', 'insert', 'blocked remark', now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9003, 1, 9004, 'friend', 'insert', repeat('x', 61), now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (9001, 1, 9004, 'friend', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change) \
         VALUES (9004, 1, 9005, 'friend', 'insert')",
        "UPDATE relationship_changes SET remark = 'changed' \
         WHERE owner_id = 9001 AND change_seq = 1",
        "DELETE FROM relationship_changes WHERE owner_id = 9001 AND change_seq = 1",
        "DELETE FROM relationship_versions WHERE owner_id = 9001",
    ] {
        expect_fail(&mut runtime_tx, invalid).await;
    }
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by, avatar_file_id) \
         VALUES (9101, 'group', 'Avatar room', 9001, 501)",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("group rooms may carry a positive avatar file id");
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO rooms (id, type, created_by, avatar_file_id) \
         VALUES (9102, 'direct', 9001, 501)",
    )
    .await;
    sqlx::query("INSERT INTO rooms (id, type, created_by) VALUES (9105, 'direct', 9001)")
        .execute(&mut *runtime_tx)
        .await
        .expect("final direct rooms can be created without an avatar");
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO rooms (id, type, name, created_by, avatar_file_id) \
         VALUES (9103, 'group', 'Zero avatar', 9001, 0)",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO rooms (id, type, name, created_by, avatar_file_id) \
         VALUES (9104, 'group', 'Negative avatar', 9001, -1)",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "UPDATE rooms SET avatar_file_id = 777 WHERE id = 9105",
    )
    .await;
    let stored_avatar: Option<i64> =
        sqlx::query_scalar("SELECT avatar_file_id FROM rooms WHERE id = 9101")
            .fetch_one(&mut *runtime_tx)
            .await
            .unwrap();
    assert_eq!(stored_avatar, Some(501));
    // 0010: group profile/policy fields, member metadata and join requests.
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, \
          join_source, inviter_user_id, operator_user_id, group_nickname, member_ex, \
          member_acl_version) \
         VALUES (9101, 9001, 1, 'owner', 0, 0, 'create', NULL, 9001, \
                 'OwnerAlias', 'owner-ex', 1), \
                (9101, 9002, 1, 'member', 0, 0, 'invite', 9001, 9001, \
                 'MemberAlias', 'member-ex', 1)",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime may write group member metadata");
    sqlx::query(
        "UPDATE rooms SET introduction = 'intro', ex = 'group-ex', \
         need_verification = 2, look_member_info = 1, apply_member_friend = 1, \
         announcement_updated_at = now(), announcement_updated_by = 9001 \
         WHERE id = 9101",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("group rooms may carry 0010 profile/policy fields");
    for invalid in [
        "UPDATE rooms SET group_type = 1 WHERE id = 9101",
        "UPDATE rooms SET need_verification = 3 WHERE id = 9101",
        "UPDATE rooms SET look_member_info = 2 WHERE id = 9101",
        "UPDATE rooms SET apply_member_friend = 2 WHERE id = 9101",
        "UPDATE rooms SET introduction = repeat('x', 501) WHERE id = 9101",
        "UPDATE rooms SET ex = repeat('x', 4097) WHERE id = 9101",
        "UPDATE rooms SET announcement_updated_by = NULL WHERE id = 9101",
        "UPDATE rooms SET announcement_updated_by = 0 \
         WHERE id = 9101 AND announcement_updated_at IS NOT NULL",
        "UPDATE rooms SET introduction = 'direct intro' WHERE id = 9105",
        "UPDATE room_members SET join_source = 'bogus' \
         WHERE room_id = 9101 AND user_id = 9001",
        "UPDATE room_members SET inviter_user_id = NULL \
         WHERE room_id = 9101 AND user_id = 9002",
        "UPDATE room_members SET join_source = 'legacy', inviter_user_id = 9001 \
         WHERE room_id = 9101 AND user_id = 9002",
        "UPDATE room_members SET group_nickname = repeat('x', 61) \
         WHERE room_id = 9101 AND user_id = 9001",
        "UPDATE room_members SET member_ex = repeat('x', 4097) \
         WHERE room_id = 9101 AND user_id = 9001",
        "UPDATE room_members SET member_acl_version = 0 \
         WHERE room_id = 9101 AND user_id = 9001",
        "UPDATE room_members SET inviter_user_id = 0 \
         WHERE room_id = 9101 AND user_id = 9002",
        "UPDATE room_members SET operator_user_id = 0 \
         WHERE room_id = 9101 AND user_id = 9001",
    ] {
        expect_fail(&mut runtime_tx, invalid).await;
    }
    sqlx::query(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (9301, 9101, 9003, 'please join', 'request')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime may create a pending group request");
    sqlx::query(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, inviter_user_id) \
         VALUES (9302, 9101, 9004, 'invite please', 'invite', 9001)",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime may create a pending group invitation request");
    sqlx::query(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, status, handled_by, resolved_at) \
         VALUES (9303, 9101, 9005, 'accepted', 'request', 'accepted', 9001, now()), \
                (9304, 9101, 9006, 'cancelled', 'request', 'cancelled', NULL, now())",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime may write terminal group request states");
    for invalid in [
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (9305, 9101, 9003, 'duplicate pending', 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, inviter_user_id) \
         VALUES (9306, 9101, 9007, 'bad source inviter', 'request', 9001)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (9307, 9101, 9008, 'invite without inviter', 'invite')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, resolved_at) \
         VALUES (9308, 9101, 9009, 'pending resolved', 'request', now())",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, handled_by) \
         VALUES (9309, 9101, 9010, 'accepted unresolved', 'request', 9001)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, resolved_at) \
         VALUES (9310, 9101, 9011, 'accepted without handler', 'request', now())",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, handled_by) \
         VALUES (9311, 9101, 9012, 'pending handler', 'request', 9001)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, status) \
         VALUES (9312, 9101, 9013, 'bad status', 'request', 'unknown')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (9313, 9101, 9014, repeat('x', 201), 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, handle_message, join_source) \
         VALUES (9314, 9101, 9015, 'ok', repeat('x', 201), 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, ex, join_source) \
         VALUES (9315, 9101, 9016, 'ok', repeat('x', 4097), 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, inviter_user_id) \
         VALUES (9316, 9101, 9017, 'bad inviter', 'invite', 0)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, handled_by, resolved_at) \
         VALUES (9317, 9101, 9018, 'bad handler', 'request', 0, now())",
        "DELETE FROM group_join_requests WHERE id = 9301",
    ] {
        expect_fail(&mut runtime_tx, invalid).await;
    }
    sqlx::query("UPDATE group_join_requests SET message = 'updated' WHERE id = 9301")
        .execute(&mut *runtime_tx)
        .await
        .expect("runtime may update a pending group request");
    // 0007 favorites, sequence and user-aggregate Outbox constraints.
    let favorite_version: i64 =
        sqlx::query_scalar("SELECT nextval('user_sticker_favorite_version_seq')")
            .fetch_one(&mut *runtime_tx)
            .await
            .expect("runtime may allocate favorite versions");
    assert!(favorite_version > 0);
    sqlx::query(
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES (9001, 501, $1)",
    )
    .bind(favorite_version)
    .execute(&mut *runtime_tx)
    .await
    .expect("runtime favorites insert");
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO user_sticker_favorites \
         (user_id, file_id, favorite_version, saved_at, removed_at) \
         VALUES (9002, 502, 1, now(), now() - interval '1 second')",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES (9003, 503, 0)",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES (9001, 501, 1)",
    )
    .await;
    sqlx::query(
        "INSERT INTO outbox_events \
         (id, event_type, schema_version, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (9901, 'file.reference.confirmed', 2, 'user', 9001, 1, 'trace-user', '{}'::jsonb)",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("user aggregate file reference event is allowed");
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO outbox_events \
         (id, event_type, schema_version, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (9902, 'message.created', 2, 'user', 9001, 1, 'trace-user', '{}'::jsonb)",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO outbox_events \
         (id, event_type, schema_version, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (9904, 'file.reference.confirmed', 2, 'other', 9001, 1, 'trace-user', '{}'::jsonb)",
    )
    .await;
    // 0008: v5 message metadata/options, 64 KiB content and 64 KiB search rows.
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content, \
          sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
          offline_push_info, client_format_version, request_fingerprint_version) \
         VALUES (9201, 9101, 1, 9001, 'v5-meta', decode(repeat('ab', 32), 'hex'), \
                 'text/plain', repeat('a', 65536), 'ios', \
                 jsonb_build_object('is_history', true), ARRAY[9002, 9003]::bigint[], true, \
                 'attached', 'extended', jsonb_build_object('title', 'T'), 2, 2)",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("v5 metadata message with 64 KiB content");
    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (9202, 9101, 2, 9001, 'v5-defaults', decode(repeat('cd', 32), 'hex'), \
                 'text/plain', 'hello')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("legacy-shaped message insert still works");
    let metadata: MessageMetadataRow = sqlx::query_as(
        "SELECT sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
                offline_push_info, client_format_version, request_fingerprint_version \
         FROM messages WHERE id = 9201",
    )
    .fetch_one(&mut *runtime_tx)
    .await
    .expect("v5 metadata is readable by runtime");
    assert_eq!(
        metadata,
        MessageMetadataRow {
            sender_platform: "ios".to_string(),
            options: json!({"is_history": true}),
            at_user_id_list: vec![9002, 9003],
            at_all: true,
            attached_info: "attached".to_string(),
            ex: "extended".to_string(),
            offline_push_info: Some(json!({"title": "T"})),
            client_format_version: 2,
            request_fingerprint_version: 2,
        }
    );
    let metadata_defaults: MessageMetadataRow = sqlx::query_as(
        "SELECT sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
                offline_push_info, client_format_version, request_fingerprint_version \
         FROM messages WHERE id = 9202",
    )
    .fetch_one(&mut *runtime_tx)
    .await
    .expect("metadata defaults are readable by runtime");
    assert_eq!(
        metadata_defaults,
        MessageMetadataRow {
            sender_platform: "unknown".to_string(),
            options: json!({}),
            at_user_id_list: Vec::new(),
            at_all: false,
            attached_info: String::new(),
            ex: String::new(),
            offline_push_info: None,
            client_format_version: 1,
            request_fingerprint_version: 1,
        }
    );
    for invalid in [
        "UPDATE messages SET options = '[]'::jsonb WHERE id = 9201",
        "UPDATE messages SET sender_platform = '' WHERE id = 9201",
        "UPDATE messages SET sender_platform = repeat('a', 33) WHERE id = 9201",
        "UPDATE messages SET attached_info = repeat('a', 4097) WHERE id = 9201",
        "UPDATE messages SET ex = repeat('a', 4097) WHERE id = 9201",
        "UPDATE messages SET offline_push_info = '[]'::jsonb WHERE id = 9201",
        "UPDATE messages SET client_format_version = 0 WHERE id = 9201",
        "UPDATE messages SET request_fingerprint_version = 0 WHERE id = 9201",
        "UPDATE messages SET at_user_id_list = array_fill(1::bigint, ARRAY[1001]) \
         WHERE id = 9201",
        "UPDATE messages SET content = repeat('a', 65537) WHERE id = 9201",
    ] {
        expect_fail(&mut runtime_tx, invalid).await;
    }
    sqlx::query(
        "INSERT INTO message_search_documents \
         (message_id, room_id, sender_id, message_version, content_type, content, created_at) \
         VALUES (9201, 9101, 9001, 1, 'text/plain', repeat('s', 65536), now())",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("search projection row");
    expect_fail(
        &mut runtime_tx,
        "UPDATE message_search_documents SET content = repeat('s', 65537) \
         WHERE message_id = 9201",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES (9203, 0, 'upsert')",
    )
    .await;
    sqlx::query(
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES (9201, 1, 'upsert')",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("search task row");
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES (9201, 1, 'upsert')",
    )
    .await;
    expect_fail(
        &mut runtime_tx,
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES (9204, 1, 'rebuild')",
    )
    .await;
    sqlx::query(
        "INSERT INTO message_stream_terminal_tasks \
         (message_id, room_id, sender_id, client_msg_id, final_content, \
          base_message_version, stream_completed_at) \
         VALUES (9201, 9101, 9001, 'stream-terminal', repeat('f', 65536), 1, now())",
    )
    .execute(&mut *runtime_tx)
    .await
    .expect("stream terminal task row");
    for invalid in [
        "UPDATE message_stream_terminal_tasks SET attempts = -1 WHERE message_id = 9201",
        "UPDATE message_stream_terminal_tasks SET client_msg_id = 'bad id' \
         WHERE message_id = 9201",
        "UPDATE message_stream_terminal_tasks SET base_message_version = 0 \
         WHERE message_id = 9201",
        "UPDATE message_stream_terminal_tasks SET final_content = repeat('f', 65537) \
         WHERE message_id = 9201",
    ] {
        expect_fail(&mut runtime_tx, invalid).await;
    }
    runtime_tx.rollback().await.unwrap();
    let runtime_ddl = sqlx::query("CREATE TABLE fresh_runtime_should_not_exist (id int)")
        .execute(&runtime)
        .await;

    assert_conversation_0011_schema(&migrator).await;
    assert_message_search_0012_schema(&migrator).await;
    assert_message_search_0013_grams_schema(&migrator).await;
    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;

    assert_eq!(applied, 24, "fresh database applied all final migrations");
    assert_eq!(business_tables, 27);
    assert_eq!(foreign_keys, 0);
    assert_eq!(uuid_columns, 0);
    assert_eq!(owner_index, 1);
    assert_eq!(runtime_dml_grants, 4);
    assert_eq!(pin_columns, 2);
    assert_eq!(pin_check, 1);
    assert_eq!(avatar_column, 1);
    assert_eq!(avatar_constraints, 2);
    assert_eq!(avatar_indexes, 0);
    assert_eq!(metadata_columns, 9);
    assert_eq!(new_tables, 3);
    assert_eq!(new_table_columns, (8, 8, 12));
    assert_eq!(new_constraints, 20);
    assert_eq!(new_indexes, 6);
    assert_eq!(new_table_grants, 3);
    assert_eq!(relationship_tables, 2);
    assert_eq!(relationship_columns, (3, 8));
    assert_eq!(relationship_checks, 7);
    assert_eq!(relationship_indexes, 6);
    assert!(relationship_version_grants, "runtime version table grants");
    assert!(relationship_change_grants, "runtime change log grants");
    assert_eq!(group_room_columns, 8);
    assert_eq!(group_member_columns, 6);
    assert_eq!(group_request_table, 1);
    assert_eq!(group_request_columns, 12);
    assert_eq!(group_room_checks, 9);
    assert_eq!(group_member_checks, 8);
    assert_eq!(group_request_checks, 10);
    assert_eq!(group_indexes, 8);
    assert!(group_request_grants, "runtime group join request grants");
    assert!(
        runtime_pin_update,
        "runtime must be able to update pin columns"
    );
    assert!(!runtime_can_create, "runtime must not have schema CREATE");
    assert_eq!(
        identity,
        ("syncwave_collaboration_runtime".to_string(), name.clone())
    );
    assert_eq!(runtime_counts, (0, 0, 0, 0));
    assert!(runtime_ddl.is_err(), "runtime must not create tables");
}

#[tokio::test]
async fn legacy_v2_database_upgrade_backfills_only_active_direct_pairs_and_keeps_history() {
    let migrate_url = required("SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "upgrade").await;
    let migrator = connect(migrator_url.as_str()).await;
    apply_batch(&migrator, MIGRATION_0001).await;
    apply_batch(&migrator, MIGRATION_0002).await;

    // Legacy v2 data: valid group, active direct pair, direct pair with a closed member,
    // and a second active direct pair.
    for sql in [
        "INSERT INTO rooms (id, type, name, created_by) VALUES (1001, 'group', 'Legacy', 501)",
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (1001, 501, 1, 'owner', 0, 0), (1001, 502, 1, 'member', 0, 0)",
        "INSERT INTO rooms (id, type, created_by) VALUES (1002, 'direct', 601)",
        "INSERT INTO room_pairs (room_id, user_low, user_high) VALUES (1002, 601, 602)",
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (1002, 601, 1, 'member', 0, 0), (1002, 602, 1, 'member', 0, 0)",
        "INSERT INTO rooms (id, type, created_by) VALUES (1003, 'direct', 603)",
        "INSERT INTO room_pairs (room_id, user_low, user_high) VALUES (1003, 603, 604)",
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (1003, 603, 1, 'member', 0, 0), \
                (1003, 604, 1, 'member', 0, 0)",
        "UPDATE room_members SET left_at = now() \
         WHERE room_id = 1003 AND user_id = 604 AND membership_epoch = 1",
        "INSERT INTO rooms (id, type, created_by) VALUES (1004, 'direct', 605)",
        "INSERT INTO room_pairs (room_id, user_low, user_high) VALUES (1004, 605, 606)",
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (1004, 605, 1, 'member', 0, 0), (1004, 606, 1, 'member', 0, 0)",
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (9001, 1001, 1, 501, 'legacy-1', decode(repeat('aa', 32), 'hex'), \
                 'text/plain', 'legacy history')",
        "UPDATE rooms SET last_seq = 1, last_change_seq = 1, \
         last_activity_at = '2026-01-02T03:04:05Z' WHERE id = 1001",
    ] {
        sqlx::query(sql)
            .execute(&migrator)
            .await
            .expect("legacy v2 fixture");
    }
    let before_rooms: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();

    apply_batch(&migrator, MIGRATION_0003).await;
    let friendships: Vec<(i64, i64)> =
        sqlx::query_as("SELECT user_low, user_high FROM friendships ORDER BY user_low, user_high")
            .fetch_all(&migrator)
            .await
            .unwrap();
    assert_eq!(friendships, vec![(601, 602), (605, 606)]);
    let contact_counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM friend_requests), \
                (SELECT count(*) FROM contact_remarks), (SELECT count(*) FROM user_blocks)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    assert_eq!(contact_counts, (0, 0, 0));
    for sql in [
        "INSERT INTO friend_requests \
         (id, requester_id, target_id, message, status, resolved_at) \
         VALUES (3001, 501, 503, 'legacy request', 'pending', NULL), \
                (3002, 504, 505, 'legacy accepted', 'accepted', now())",
        "INSERT INTO contact_remarks (owner_id, friend_id, remark) \
         VALUES (601, 602, 'legacy remark')",
        "INSERT INTO user_blocks (owner_id, blocked_id) VALUES (701, 702)",
    ] {
        sqlx::query(sql)
            .execute(&migrator)
            .await
            .expect("legacy relationship fixture");
    }

    apply_batch(&migrator, MIGRATION_0004).await;
    let after_rooms: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let room_defaults: Vec<(i64, String, String, i64, bool)> = sqlx::query_as(
        "SELECT id, status, announcement, profile_version, mute_all FROM rooms ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let legacy_message: (String, String, i64) =
        sqlx::query_as("SELECT content_type, content, room_seq FROM messages WHERE id = 9001")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let legacy_activity: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT last_activity_at FROM rooms WHERE id = 1001")
            .fetch_one(&migrator)
            .await
            .unwrap();
    // The role CHECK now accepts admin while keeping the active owner invariant.
    sqlx::query("UPDATE room_members SET role = 'admin' WHERE room_id = 1001 AND user_id = 502")
        .execute(&migrator)
        .await
        .expect("admin role allowed after 0004");
    let invalid_role = sqlx::query(
        "UPDATE room_members SET role = 'moderator' WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let second_owner = sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (1001, 504, 1, 'owner', 0, 0)",
    )
    .execute(&migrator)
    .await;
    let direct_group_field =
        sqlx::query("UPDATE rooms SET announcement = 'not allowed for direct' WHERE id = 1002")
            .execute(&migrator)
            .await;

    apply_batch(&migrator, MIGRATION_0005).await;
    let pin_defaults: Vec<(bool, i64)> =
        sqlx::query_as("SELECT DISTINCT pinned, preferences_version FROM room_members")
            .fetch_all(&migrator)
            .await
            .unwrap();
    let invalid_pin_version = sqlx::query(
        "UPDATE room_members SET preferences_version = 0 \
         WHERE room_id = 1001 AND user_id = 501 AND membership_epoch = 1",
    )
    .execute(&migrator)
    .await;
    apply_batch(&migrator, MIGRATION_0006).await;
    let avatar_defaults: Vec<(i64, Option<i64>)> =
        sqlx::query_as("SELECT id, avatar_file_id FROM rooms ORDER BY id")
            .fetch_all(&migrator)
            .await
            .unwrap();
    let after_avatar_rooms: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let legacy_avatar = sqlx::query("UPDATE rooms SET avatar_file_id = 7 WHERE id = 1002")
        .execute(&migrator)
        .await;
    let legacy_avatar_zero = sqlx::query("UPDATE rooms SET avatar_file_id = 0 WHERE id = 1001")
        .execute(&migrator)
        .await;
    let legacy_group_avatar =
        sqlx::query("UPDATE rooms SET avatar_file_id = 123456789 WHERE id = 1001")
            .execute(&migrator)
            .await;
    let repeated_0006 = sqlx::raw_sql(MIGRATION_0006).execute(&migrator).await;
    let foreign_keys_after_0006: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let avatar_indexes_after_0006: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexdef ILIKE '%avatar_file_id%'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let avatar_column_after_0006: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'rooms' \
           AND column_name = 'avatar_file_id'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    // 0006 -> 0007 upgrade on the same existing data.
    apply_batch(&migrator, MIGRATION_0007).await;
    let favorite_rows_after_0007: i64 =
        sqlx::query_scalar("SELECT count(*) FROM user_sticker_favorites")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let avatar_after_0007: Option<i64> =
        sqlx::query_scalar("SELECT avatar_file_id FROM rooms WHERE id = 1001")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let aggregate_allows_user: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND conname = 'outbox_aggregate_type'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let repeated_0007 = sqlx::raw_sql(MIGRATION_0007).execute(&migrator).await;
    let foreign_keys_after_0007: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    // 0007 -> 0008 upgrade on the same existing legacy message.
    apply_batch(&migrator, MIGRATION_0008).await;
    let legacy_metadata: MessageMetadataRow = sqlx::query_as(
        "SELECT sender_platform, options, at_user_id_list, at_all, attached_info, ex, \
                offline_push_info, client_format_version, request_fingerprint_version \
         FROM messages WHERE id = 9001",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let after_0008: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let new_tables_after_0008: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_name IN \
           ('message_search_documents','message_search_tasks', \
            'message_stream_terminal_tasks')",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let content_size_after_0008: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND conname = 'messages_content_size'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let repeated_0008 = sqlx::raw_sql(MIGRATION_0008).execute(&migrator).await;
    let foreign_keys_after_0008: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    apply_batch(&migrator, MIGRATION_0009).await;
    let legacy_friend_requests: Vec<(i64, i64, i64, String, String)> = sqlx::query_as(
        "SELECT id, requester_id, target_id, message, status \
         FROM friend_requests ORDER BY id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let legacy_contact_remarks: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT owner_id, friend_id, remark FROM contact_remarks ORDER BY owner_id, friend_id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let legacy_blocks: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT owner_id, blocked_id FROM user_blocks ORDER BY owner_id, blocked_id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let relationship_rows_after_0009: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM relationship_versions), \
                (SELECT count(*) FROM relationship_changes)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let after_0009: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let repeated_0009 = sqlx::raw_sql(MIGRATION_0009).execute(&migrator).await;
    let foreign_keys_after_0009: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    apply_batch(&migrator, MIGRATION_0010).await;
    let legacy_group_room_defaults: Vec<LegacyGroupRoomDefaults> = sqlx::query_as(
        "SELECT DISTINCT introduction, ex, group_type, need_verification, \
                look_member_info, apply_member_friend, \
                announcement_updated_at, announcement_updated_by \
         FROM rooms",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let legacy_member_acl_mismatches: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM room_members m JOIN rooms r ON r.id = m.room_id \
         WHERE m.member_acl_version <> r.acl_version",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let legacy_group_member_metadata: Vec<LegacyGroupMemberMetadata> = sqlx::query_as(
        "SELECT DISTINCT join_source, inviter_user_id, operator_user_id, \
                group_nickname, member_ex FROM room_members",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let legacy_group_requests: i64 = sqlx::query_scalar("SELECT count(*) FROM group_join_requests")
        .fetch_one(&migrator)
        .await
        .unwrap();
    let after_0010: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let legacy_group_type_invalid = sqlx::query("UPDATE rooms SET group_type = 1 WHERE id = 1001")
        .execute(&migrator)
        .await;
    let legacy_direct_intro_invalid =
        sqlx::query("UPDATE rooms SET introduction = 'direct intro' WHERE id = 1002")
            .execute(&migrator)
            .await;
    let legacy_invite_inviter_invalid = sqlx::query(
        "UPDATE room_members SET join_source = 'invite' \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_member_acl_invalid = sqlx::query(
        "UPDATE room_members SET member_acl_version = 0 \
         WHERE room_id = 1001 AND user_id = 501",
    )
    .execute(&migrator)
    .await;
    let repeated_0010 = sqlx::raw_sql(MIGRATION_0010).execute(&migrator).await;
    apply_batch(&migrator, MIGRATION_0011).await;
    let legacy_conversation_member_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM room_members")
            .fetch_one(&migrator)
            .await
            .unwrap();
    let legacy_conversation_defaults: Vec<LegacyConversationMemberDefaults> = sqlx::query_as(
        "SELECT DISTINCT recv_msg_opt, attached_info, is_private_chat, ex, \
                is_msg_destruct, msg_destruct_time, latest_msg_destruct_time, \
                min_seq, hidden, hidden_through_seq \
         FROM room_members",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    let legacy_conversation_invalid_recv = sqlx::query(
        "UPDATE room_members SET recv_msg_opt = 3 \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_attached = sqlx::query(
        "UPDATE room_members SET attached_info = repeat('a', 4097) \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_ex = sqlx::query(
        "UPDATE room_members SET ex = repeat('a', 4097) \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_destruct_window = sqlx::query(
        "UPDATE room_members SET is_msg_destruct = true, msg_destruct_time = 0 \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_destruct_range = sqlx::query(
        "UPDATE room_members SET msg_destruct_time = 2592001 \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_min_seq = sqlx::query(
        "UPDATE room_members SET min_seq = -1 \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_read_order = sqlx::query(
        "UPDATE room_members SET min_seq = last_read_seq + 1 \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_conversation_invalid_hidden_seq = sqlx::query(
        "UPDATE room_members SET hidden_through_seq = -1 \
         WHERE room_id = 1001 AND user_id = 502",
    )
    .execute(&migrator)
    .await;
    let legacy_duplicate_active_member = sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (1001, 501, 2, 'member', 0, 0)",
    )
    .execute(&migrator)
    .await;
    let after_0011: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM rooms), (SELECT count(*) FROM room_members), \
                (SELECT count(*) FROM messages)",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let repeated_0011 = sqlx::raw_sql(MIGRATION_0011).execute(&migrator).await;
    let foreign_keys_after_0011: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let foreign_keys_after_0010: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND contype = 'f'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let runtime = connect(fresh_runtime_url.as_str()).await;
    let runtime_friendships: i64 = sqlx::query_scalar("SELECT count(*) FROM friendships")
        .fetch_one(&runtime)
        .await
        .unwrap();
    let runtime_favorites: i64 = sqlx::query_scalar("SELECT count(*) FROM user_sticker_favorites")
        .fetch_one(&runtime)
        .await
        .unwrap();
    let runtime_group_requests: i64 =
        sqlx::query_scalar("SELECT count(*) FROM group_join_requests")
            .fetch_one(&runtime)
            .await
            .unwrap();
    let runtime_ddl = sqlx::query("CREATE TABLE upgrade_runtime_should_not_exist (id int)")
        .execute(&runtime)
        .await;
    assert_conversation_0011_schema(&migrator).await;
    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;

    assert_eq!(
        before_rooms, after_rooms,
        "upgrade must not rewrite history"
    );
    assert_eq!(
        before_rooms, after_avatar_rooms,
        "0006 must not rewrite room/member/message history"
    );
    assert_eq!(before_rooms, (4, 8, 1));
    assert_eq!(
        room_defaults,
        vec![
            (1001, "active".into(), "".into(), 1, false),
            (1002, "active".into(), "".into(), 1, false),
            (1003, "active".into(), "".into(), 1, false),
            (1004, "active".into(), "".into(), 1, false),
        ]
    );
    assert_eq!(
        legacy_message,
        ("text/plain".into(), "legacy history".into(), 1)
    );
    assert_eq!(
        legacy_activity,
        chrono::DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    );
    assert!(
        invalid_role.is_err(),
        "role CHECK must reject unknown roles"
    );
    assert!(
        second_owner.is_err(),
        "room_members_active_owner must reject a second active owner"
    );
    assert!(
        direct_group_field.is_err(),
        "direct rooms must reject group-only fields"
    );
    assert_eq!(pin_defaults, vec![(false, 1)]);
    assert!(
        invalid_pin_version.is_err(),
        "room_members_preferences_version_positive must reject 0"
    );
    assert_eq!(
        avatar_defaults,
        vec![(1001, None), (1002, None), (1003, None), (1004, None),],
        "existing rooms start with a NULL avatar after 0006"
    );
    assert!(
        legacy_avatar.is_err(),
        "direct rooms can never store an avatar"
    );
    assert!(legacy_avatar_zero.is_err(), "avatar ids must be positive");
    assert_eq!(
        legacy_group_avatar.unwrap().rows_affected(),
        1,
        "group rooms keep a positive Files id after 0006"
    );
    assert!(
        repeated_0006.is_err(),
        "0006 is forward-only and not re-runnable in place"
    );
    assert_eq!(foreign_keys_after_0006, 0);
    assert_eq!(avatar_indexes_after_0006, 0);
    assert_eq!(avatar_column_after_0006, 1);
    assert_eq!(favorite_rows_after_0007, 0, "0007 starts with no favorites");
    assert_eq!(
        avatar_after_0007,
        Some(123456789),
        "0007 keeps the 0006 avatar data"
    );
    assert!(aggregate_allows_user.contains("'user'"));
    assert!(
        repeated_0007.is_err(),
        "0007 is forward-only and not re-runnable in place"
    );
    assert_eq!(foreign_keys_after_0007, 0);
    assert_eq!(
        legacy_metadata,
        MessageMetadataRow {
            sender_platform: "unknown".to_string(),
            options: json!({}),
            at_user_id_list: Vec::new(),
            at_all: false,
            attached_info: String::new(),
            ex: String::new(),
            offline_push_info: None,
            client_format_version: 1,
            request_fingerprint_version: 1,
        },
        "0008 must add metadata defaults without rewriting the legacy message"
    );
    assert_eq!(
        after_0008, before_rooms,
        "0008 must preserve legacy room/member/message data"
    );
    assert_eq!(
        legacy_friend_requests,
        vec![
            (
                3001,
                501,
                503,
                "legacy request".to_string(),
                "pending".to_string()
            ),
            (
                3002,
                504,
                505,
                "legacy accepted".to_string(),
                "accepted".to_string()
            ),
        ],
        "0009 must preserve existing friend requests"
    );
    assert_eq!(
        legacy_contact_remarks,
        vec![(601, 602, "legacy remark".to_string())],
        "0009 must preserve existing private remarks"
    );
    assert_eq!(
        legacy_blocks,
        vec![(701, 702)],
        "0009 must preserve existing blocks"
    );
    assert_eq!(
        relationship_rows_after_0009,
        (0, 0),
        "0009 starts with an empty relationship change log"
    );
    assert_eq!(
        after_0009, before_rooms,
        "0009 must not rewrite room/member/message data used by the direct-message gate"
    );
    assert!(
        repeated_0009.is_err(),
        "0009 is forward-only and not re-runnable in place"
    );
    assert_eq!(foreign_keys_after_0009, 0);
    assert_eq!(new_tables_after_0008, 3);
    assert!(
        content_size_after_0008.contains("65536"),
        "0008 must expand the message content DB bound to 64 KiB: {content_size_after_0008}"
    );
    assert!(
        repeated_0008.is_err(),
        "0008 is forward-only and not re-runnable in place"
    );
    assert_eq!(foreign_keys_after_0008, 0);
    assert_eq!(runtime_favorites, 0);
    assert_eq!(runtime_friendships, 2);
    assert_eq!(
        legacy_group_room_defaults,
        vec![(
            String::new(),
            String::new(),
            2i16,
            0i16,
            0i16,
            0i16,
            None,
            None
        )],
        "0010 must backfill existing room group fields with safe defaults"
    );
    assert_eq!(
        legacy_member_acl_mismatches, 0,
        "0010 must backfill member_acl_version from the room ACL version"
    );
    assert_eq!(
        legacy_group_member_metadata,
        vec![(
            "legacy".to_string(),
            None,
            None,
            String::new(),
            String::new()
        )],
        "0010 must backfill legacy member metadata without inventing operators"
    );
    assert_eq!(
        legacy_group_requests, 0,
        "0010 starts with no join requests"
    );
    assert_eq!(
        after_0010, before_rooms,
        "0010 must preserve existing rooms/members/messages"
    );
    assert!(
        legacy_group_type_invalid.is_err(),
        "0010 group_type must be limited to working group"
    );
    assert!(
        legacy_direct_intro_invalid.is_err(),
        "0010 must keep group-only fields empty on direct rooms"
    );
    assert!(
        legacy_invite_inviter_invalid.is_err(),
        "0010 invite memberships must carry an inviter"
    );
    assert!(
        legacy_member_acl_invalid.is_err(),
        "0010 member_acl_version must be positive"
    );
    assert!(
        repeated_0010.is_err(),
        "0010 is forward-only and not re-runnable in place"
    );
    assert_eq!(foreign_keys_after_0010, 0);
    assert_eq!(runtime_group_requests, 0);
    assert_eq!(
        legacy_conversation_member_count, 8,
        "0011 must cover every existing active/closed member row"
    );
    assert_eq!(
        legacy_conversation_defaults,
        vec![(
            0i16,
            String::new(),
            false,
            String::new(),
            false,
            0i32,
            None,
            0i64,
            false,
            0i64
        )],
        "0011 must backfill existing members with safe conversation defaults"
    );
    assert!(
        legacy_conversation_invalid_recv.is_err(),
        "0011 recv_msg_opt must be limited to 0..2"
    );
    assert!(
        legacy_conversation_invalid_attached.is_err(),
        "0011 attached_info must fit 4096 bytes"
    );
    assert!(
        legacy_conversation_invalid_ex.is_err(),
        "0011 ex must fit 4096 bytes"
    );
    assert!(
        legacy_conversation_invalid_destruct_window.is_err(),
        "enabled retention requires a positive window"
    );
    assert!(
        legacy_conversation_invalid_destruct_range.is_err(),
        "0011 retention window must not exceed 30 days"
    );
    assert!(
        legacy_conversation_invalid_min_seq.is_err(),
        "0011 min_seq must be non-negative"
    );
    assert!(
        legacy_conversation_invalid_read_order.is_err(),
        "0011 last_read_seq must not lag behind min_seq"
    );
    assert!(
        legacy_conversation_invalid_hidden_seq.is_err(),
        "0011 hidden_through_seq must be non-negative"
    );
    assert!(
        legacy_duplicate_active_member.is_err(),
        "0011 must preserve the active member pair uniqueness constraint"
    );
    assert_eq!(
        after_0011, before_rooms,
        "0011 must preserve rooms/members/messages"
    );
    assert!(
        repeated_0011.is_err(),
        "0011 is forward-only and not re-runnable in place"
    );
    assert_eq!(foreign_keys_after_0011, 0);
    assert!(runtime_ddl.is_err(), "runtime must not create tables");
}

#[tokio::test]
async fn failed_group_management_preflight_rolls_back_every_ddl_statement() {
    let migrate_url = required("SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, _runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "rollback").await;
    let migrator = connect(migrator_url.as_str()).await;
    apply_batch(&migrator, MIGRATION_0001).await;
    apply_batch(&migrator, MIGRATION_0002).await;
    for sql in [
        "INSERT INTO rooms (id, type, name, created_by) VALUES (2001, 'group', 'Ownerless', 701)",
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (2001, 702, 1, 'member', 0, 0)",
        "INSERT INTO rooms (id, type, created_by) VALUES (2002, 'direct', 703)",
        "INSERT INTO room_members (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (2002, 703, 1, 'owner', 0, 0), (2002, 704, 1, 'member', 0, 0)",
    ] {
        sqlx::query(sql)
            .execute(&migrator)
            .await
            .expect("invalid preflight fixture");
    }
    let mut tx = migrator.begin().await.unwrap();
    let result = sqlx::raw_sql(MIGRATION_0004).execute(&mut *tx).await;
    assert!(result.is_err(), "preflight must reject invalid owner data");
    let message = result.unwrap_err().to_string();
    assert!(
        message.contains("group_management_preflight_failed"),
        "unexpected preflight error: {message}"
    );
    tx.rollback()
        .await
        .expect("rollback failed preflight batch");
    let status_column: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND table_name = 'rooms' AND column_name = 'status'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let role_definition: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace AND conname = 'room_members_role'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let owner_index: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'room_members_active_owner'",
    )
    .fetch_one(&migrator)
    .await
    .unwrap();
    let rooms: i64 = sqlx::query_scalar("SELECT count(*) FROM rooms")
        .fetch_one(&migrator)
        .await
        .unwrap();
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;

    assert_eq!(
        status_column, 0,
        "failed preflight must not add rooms.status"
    );
    assert!(
        !role_definition.contains("admin"),
        "failed preflight must not alter the role CHECK: {role_definition}"
    );
    assert_eq!(
        owner_index, 0,
        "failed preflight must not create the owner index"
    );
    assert_eq!(rooms, 2, "failed preflight must not modify existing rows");
}

#[tokio::test]
async fn message_search_0012_backfills_current_messages_and_adds_retry_state() {
    let migrate_url = required("SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "search0012").await;
    let migrator = connect(migrator_url.as_str()).await;
    let runtime = connect(fresh_runtime_url.as_str()).await;
    for migration in [
        MIGRATION_0001,
        MIGRATION_0002,
        MIGRATION_0003,
        MIGRATION_0004,
        MIGRATION_0005,
        MIGRATION_0006,
        MIGRATION_0007,
        MIGRATION_0008,
        MIGRATION_0009,
        MIGRATION_0010,
        MIGRATION_0011,
    ] {
        apply_batch(&migrator, migration).await;
    }
    for sql in [
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES (8801, 'group', 'Search 0012', 8800)",
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version) \
         VALUES (8802, 8801, 1, 8800, 'search-0012-existing', \
                 decode(repeat('ab', 32), 'hex'), 'text/plain', 'existing task', 1)",
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version) \
         VALUES (8803, 8801, 2, 8800, 'search-0012-active', \
                 decode(repeat('ac', 32), 'hex'), 'text/plain', 'needs task', 1)",
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, \
          content_type, content, version, recalled_at, recalled_by) \
         VALUES (8804, 8801, 3, 8800, 'search-0012-recalled', \
                 decode(repeat('ad', 32), 'hex'), 'text/plain', '', 2, now(), 8800)",
        "INSERT INTO message_search_tasks (message_id, message_version, operation) \
         VALUES (8802, 1, 'upsert')",
    ] {
        sqlx::query(sql)
            .execute(&migrator)
            .await
            .expect("0012 search fixture");
    }

    apply_batch(&migrator, MIGRATION_0012).await;
    assert_message_search_0012_schema(&migrator).await;

    let tasks: Vec<(i64, i32, String, i32, Option<String>)> = sqlx::query_as(
        "SELECT message_id, message_version, operation, attempts, last_error_code \
         FROM message_search_tasks \
         ORDER BY message_id, message_version, operation",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    assert_eq!(
        tasks,
        vec![
            (8802, 1, "upsert".to_owned(), 0, None),
            (8803, 1, "upsert".to_owned(), 0, None),
            (8804, 2, "delete".to_owned(), 0, None),
        ],
        "0012 must backfill current messages without duplicating existing tasks"
    );
    let timestamps: Vec<(bool, bool)> = sqlx::query_as(
        "SELECT available_at IS NOT NULL, updated_at IS NOT NULL \
         FROM message_search_tasks ORDER BY message_id",
    )
    .fetch_all(&migrator)
    .await
    .unwrap();
    assert_eq!(timestamps, vec![(true, true), (true, true), (true, true)]);

    let runtime_usable: i32 = sqlx::query_scalar(
        "UPDATE message_search_tasks SET last_error_code = 'retry_probe' \
         WHERE message_id = 8803 RETURNING attempts",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        runtime_usable, 0,
        "runtime remains able to update retry state"
    );

    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}

#[tokio::test]
async fn message_search_0013_adds_grams_index_and_fold_functions() {
    let migrate_url = required("SYNCWAVE_TEST_COLLABORATION_MIGRATE_POSTGRES_URL");
    let runtime_url = required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL");
    let admin_base = admin_base_url(&migrate_url);
    let (name, admin, migrator_url, fresh_runtime_url) =
        create_temp_database(&admin_base, &migrate_url, &runtime_url, "search0013").await;
    let migrator = connect(migrator_url.as_str()).await;
    let runtime = connect(fresh_runtime_url.as_str()).await;
    for migration in [
        MIGRATION_0001,
        MIGRATION_0002,
        MIGRATION_0003,
        MIGRATION_0004,
        MIGRATION_0005,
        MIGRATION_0006,
        MIGRATION_0007,
        MIGRATION_0008,
        MIGRATION_0009,
        MIGRATION_0010,
        MIGRATION_0011,
        MIGRATION_0012,
    ] {
        apply_batch(&migrator, migration).await;
    }
    sqlx::query(
        "INSERT INTO message_search_documents \
         (message_id, room_id, sender_id, message_version, content_type, content, created_at) \
         VALUES (9901, 9900, 9900, 1, 'text/plain', 'Straße 世界', now())",
    )
    .execute(&migrator)
    .await
    .expect("0013 search document fixture");

    apply_batch(&migrator, MIGRATION_0013).await;
    assert_message_search_0013_grams_schema(&migrator).await;

    let matches: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_search_documents \
         WHERE public.syncwave_search_document_grams(content) @> \
                   public.syncwave_search_query_grams('STRASSE') \
           AND strpos(public.syncwave_search_fold(content), \
                      public.syncwave_search_fold('STRASSE')) > 0",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(matches, 1, "0013 runtime gram match");

    runtime.close().await;
    migrator.close().await;
    drop_temp_database(&admin, &name).await;
    admin.close().await;
}
