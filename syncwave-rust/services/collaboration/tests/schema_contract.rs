use sqlx::{postgres::PgPoolOptions, Postgres, Transaction};
use std::time::Duration;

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
async fn collaboration_schema_constraints_and_role_isolation() {
    let runtime_url = required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL");
    let runtime = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&runtime_url)
        .await
        .expect("runtime connects");
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema='public' AND table_name IN \
         ('rooms','room_pairs','room_members','messages','room_events', \
          'user_control_events','user_sync_counters','outbox_events', \
          'friend_requests','friendships','contact_remarks','user_blocks', \
          'user_sticker_favorites','relationship_versions', \
          'relationship_changes','group_join_requests') \
         ORDER BY table_name",
    )
    .fetch_all(&runtime)
    .await
    .unwrap();
    assert_eq!(
        tables,
        vec![
            "contact_remarks",
            "friend_requests",
            "friendships",
            "group_join_requests",
            "messages",
            "outbox_events",
            "relationship_changes",
            "relationship_versions",
            "room_events",
            "room_members",
            "room_pairs",
            "rooms",
            "user_blocks",
            "user_control_events",
            "user_sticker_favorites",
            "user_sync_counters"
        ]
    );
    let identity: (String, String) = sqlx::query_as("SELECT current_user, current_database()")
        .fetch_one(&runtime)
        .await
        .unwrap();
    let expected_database = url::Url::parse(&runtime_url)
        .expect("valid runtime URL")
        .path()
        .trim_start_matches('/')
        .to_string();
    assert_eq!(
        identity,
        (
            "syncwave_collaboration_runtime".to_string(),
            expected_database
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
        "collaboration schema must not contain foreign keys"
    );
    let id_columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT table_name::text, column_name::text, data_type::text \
         FROM information_schema.columns \
         WHERE table_schema = 'public' \
         AND table_name IN ('rooms','room_pairs','room_members','messages','room_events', \
                            'user_control_events','user_sync_counters','outbox_events', \
                            'friend_requests','friendships','contact_remarks','user_blocks', \
                            'user_sticker_favorites','relationship_versions', \
                            'relationship_changes','group_join_requests') \
         AND column_name IN ('id','created_by','room_id','user_low','user_high','user_id', \
                             'sender_id','recalled_by','message_id','aggregate_id', \
                             'requester_id','target_id','owner_id','friend_id','blocked_id', \
                             'avatar_file_id','file_id','favorite_version', \
                             'announcement_updated_by','inviter_user_id', \
                             'operator_user_id','handled_by') \
         ORDER BY table_name, column_name",
    )
    .fetch_all(&runtime)
    .await
    .unwrap();
    let actual_id_columns: Vec<(&str, &str, &str)> = id_columns
        .iter()
        .map(|(table, column, data_type)| (table.as_str(), column.as_str(), data_type.as_str()))
        .collect();
    assert_eq!(
        actual_id_columns,
        vec![
            ("contact_remarks", "friend_id", "bigint"),
            ("contact_remarks", "owner_id", "bigint"),
            ("friend_requests", "id", "bigint"),
            ("friend_requests", "requester_id", "bigint"),
            ("friend_requests", "target_id", "bigint"),
            ("friendships", "user_high", "bigint"),
            ("friendships", "user_low", "bigint"),
            ("group_join_requests", "handled_by", "bigint"),
            ("group_join_requests", "id", "bigint"),
            ("group_join_requests", "inviter_user_id", "bigint"),
            ("group_join_requests", "room_id", "bigint"),
            ("group_join_requests", "user_id", "bigint"),
            ("messages", "id", "bigint"),
            ("messages", "recalled_by", "bigint"),
            ("messages", "room_id", "bigint"),
            ("messages", "sender_id", "bigint"),
            ("outbox_events", "aggregate_id", "bigint"),
            ("outbox_events", "id", "bigint"),
            ("relationship_changes", "owner_id", "bigint"),
            ("relationship_changes", "target_id", "bigint"),
            ("relationship_versions", "owner_id", "bigint"),
            ("room_events", "message_id", "bigint"),
            ("room_events", "room_id", "bigint"),
            ("room_members", "inviter_user_id", "bigint"),
            ("room_members", "operator_user_id", "bigint"),
            ("room_members", "room_id", "bigint"),
            ("room_members", "user_id", "bigint"),
            ("room_pairs", "room_id", "bigint"),
            ("room_pairs", "user_high", "bigint"),
            ("room_pairs", "user_low", "bigint"),
            ("rooms", "announcement_updated_by", "bigint"),
            ("rooms", "avatar_file_id", "bigint"),
            ("rooms", "created_by", "bigint"),
            ("rooms", "id", "bigint"),
            ("user_blocks", "blocked_id", "bigint"),
            ("user_blocks", "owner_id", "bigint"),
            ("user_control_events", "room_id", "bigint"),
            ("user_control_events", "user_id", "bigint"),
            ("user_sticker_favorites", "favorite_version", "bigint"),
            ("user_sticker_favorites", "file_id", "bigint"),
            ("user_sticker_favorites", "user_id", "bigint"),
            ("user_sync_counters", "user_id", "bigint"),
        ]
    );
    let uuid_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'public' AND data_type = 'uuid'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(uuid_columns, 0, "legacy UUID columns are not allowed");
    let active_pair_index: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_indexes \
         WHERE schemaname = 'public' AND indexname = 'room_members_active_pair' \
           AND indexdef ILIKE 'CREATE UNIQUE INDEX%'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        active_pair_index, 1,
        "active room member uniqueness must remain enforced"
    );
    let event_type_check: String = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint \
         WHERE connamespace = 'public'::regnamespace \
           AND conname = 'user_control_events_type'",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert!(
        event_type_check.contains("'conversation.changed'"),
        "user_control_events must allow conversation.changed: {event_type_check}"
    );
    let conversation_checks: i64 = sqlx::query_scalar(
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
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(
        conversation_checks, 8,
        "0011 conversation CHECK constraints"
    );

    let mut tx = runtime.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES (201, 'group', 'P1 Group', \
                 301)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid group room");
    sqlx::query(
        "INSERT INTO rooms (id, type, created_by) \
         VALUES (202, 'direct', \
                 301)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid direct room");
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES ('00000000-0000-0000-0000-000000000299', 'group', 'Legacy UUID', 301)",
    )
    .await;

    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES (203, 'channel', 'Bad', \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, created_by) \
         VALUES (204, 'group', \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES (205, 'direct', 'Named', \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES (206, 'group', '', \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by) \
         VALUES (207, 'group', repeat('x', 61), \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, last_seq, created_by) \
         VALUES (208, 'direct', -1, \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, acl_version, created_by) \
         VALUES (209, 'direct', 0, \
                 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, created_by, announcement) \
         VALUES (220, 'direct', 301, 'direct announcement')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, created_by, status) \
         VALUES (221, 'direct', 301, 'disbanded')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, created_by, profile_version) \
         VALUES (222, 'direct', 301, 2)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, created_by, mute_all) \
         VALUES (223, 'direct', 301, true)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by, announcement) \
         VALUES (224, 'group', 'Ok', 301, repeat('x', 501))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by, status) \
         VALUES (225, 'group', 'Ok', 301, 'closed')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by, profile_version) \
         VALUES (226, 'group', 'Ok', 301, 0)",
    )
    .await;
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by, status, announcement, profile_version, mute_all) \
         VALUES (227, 'group', 'Disbanded group', 301, 'disbanded', '', 1, false)",
    )
    .execute(&mut *tx)
    .await
    .expect("group rooms may carry group management fields");
    sqlx::query(
        "INSERT INTO rooms (id, type, name, created_by, avatar_file_id) \
         VALUES (228, 'group', 'Avatar group', 301, 555)",
    )
    .execute(&mut *tx)
    .await
    .expect("group rooms may carry a positive avatar file id");
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, created_by, avatar_file_id) \
         VALUES (229, 'direct', 301, 555)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by, avatar_file_id) \
         VALUES (230, 'group', 'Zero avatar', 301, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO rooms (id, type, name, created_by, avatar_file_id) \
         VALUES (231, 'group', 'Negative avatar', 301, -5)",
    )
    .await;
    expect_fail(
        &mut tx,
        "UPDATE rooms SET avatar_file_id = 555 WHERE id = 202",
    )
    .await;
    sqlx::query("UPDATE rooms SET avatar_file_id = NULL WHERE id = 228")
        .execute(&mut *tx)
        .await
        .expect("group avatar can be cleared");

    sqlx::query(
        "INSERT INTO room_pairs (room_id, user_low, user_high) \
         VALUES (202, \
                 301, \
                 302)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid direct pair");
    sqlx::query(
        "INSERT INTO rooms (id, type, created_by) \
         VALUES (210, 'direct', \
                 301)",
    )
    .execute(&mut *tx)
    .await
    .expect("extra direct room");
    expect_fail(
        &mut tx,
        "INSERT INTO room_pairs (room_id, user_low, user_high) \
         VALUES (210, \
                 301, \
                 302)",
    )
    .await;
    sqlx::query(
        "INSERT INTO rooms (id, type, created_by) \
         VALUES (211, 'direct', \
                 301)",
    )
    .execute(&mut *tx)
    .await
    .expect("extra direct room for order check");
    expect_fail(
        &mut tx,
        "INSERT INTO room_pairs (room_id, user_low, user_high) \
         VALUES (211, \
                 302, \
                 301)",
    )
    .await;

    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 301, 1, 'owner', 0, 0)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid group owner");
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 302, 1, 'member', 0, 0), \
                (202, \
                 301, 1, 'member', 0, 0), \
                (202, \
                 302, 1, 'member', 0, 0)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid active members");
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 301, 2, 'member', 0, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 303, 1, 'member', 5, 4)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 303, 1, 'moderator', 0, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 303, 0, 'member', 0, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq, joined_at, left_at) \
         VALUES (201, \
                 303, 1, 'member', 0, 0, \
                 now(), now() - interval '1 minute')",
    )
    .await;
    sqlx::query(
        "UPDATE room_members SET left_at = now() \
         WHERE room_id = 201 \
           AND user_id = 302 \
           AND membership_epoch = 1",
    )
    .execute(&mut *tx)
    .await
    .expect("close old membership");
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, \
                 302, 2, 'member', 3, 3)",
    )
    .execute(&mut *tx)
    .await
    .expect("rejoin keeps a new active epoch");
    sqlx::query(
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, 303, 1, 'admin', 0, 0)",
    )
    .execute(&mut *tx)
    .await
    .expect("admin role is valid");
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, 304, 1, 'owner', 0, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_members \
         (room_id, user_id, membership_epoch, role, join_seq, last_read_seq) \
         VALUES (201, 303, 1, 'member', 0, 0)",
    )
    .await;
    let pin_defaults: (bool, i64) = sqlx::query_as(
        "SELECT pinned, preferences_version FROM room_members \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("pin columns have defaults");
    assert_eq!(pin_defaults, (false, 1));
    sqlx::query(
        "UPDATE room_members SET pinned = true, \
         preferences_version = preferences_version + 1 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
    )
    .execute(&mut *tx)
    .await
    .expect("pin target update is allowed");
    let pinned: (bool, i64) = sqlx::query_as(
        "SELECT pinned, preferences_version FROM room_members \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("pin target update is readable");
    assert_eq!(pinned, (true, 2));
    expect_fail(
        &mut tx,
        "UPDATE room_members SET preferences_version = 0 \
         WHERE room_id = 202 AND user_id = 301 AND membership_epoch = 1",
    )
    .await;
    let conversation_defaults: (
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
    ) = sqlx::query_as(
        "SELECT recv_msg_opt, attached_info, is_private_chat, ex, \
                is_msg_destruct, msg_destruct_time, latest_msg_destruct_time, \
                min_seq, hidden, hidden_through_seq \
         FROM room_members \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("0011 conversation columns have defaults");
    assert_eq!(
        conversation_defaults,
        (
            0,
            String::new(),
            false,
            String::new(),
            false,
            0,
            None,
            0,
            false,
            0
        )
    );
    for invalid in [
        "UPDATE room_members SET recv_msg_opt = 3 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET attached_info = repeat('a', 4097) \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET ex = repeat('a', 4097) \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET is_msg_destruct = true, msg_destruct_time = 0 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET msg_destruct_time = 2592001 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET min_seq = -1 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET min_seq = last_read_seq + 1 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET hidden_through_seq = -1 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
    ] {
        expect_fail(&mut tx, invalid).await;
    }

    sqlx::query(
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (401, \
                 201, 1, \
                 301, 'msg-1', \
                 decode(repeat('aa', 32), 'hex'), 'text/plain', 'hello')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid message");
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (402, \
                 201, 1, \
                 302, 'msg-2', \
                 decode(repeat('bb', 32), 'hex'), 'text/plain', 'hello')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (403, \
                 201, 2, \
                 301, 'msg-1', \
                 decode(repeat('aa', 32), 'hex'), 'text/plain', 'hello')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (404, \
                 201, 2, \
                 302, 'bad id', \
                 decode(repeat('aa', 32), 'hex'), 'text/plain', 'hello')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (405, \
                 201, 2, \
                 302, 'msg-5', \
                 decode(repeat('aa', 32), 'hex'), 'text/plain', repeat('x', 65537))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content) \
         VALUES (406, \
                 201, 2, \
                 302, 'msg-6', \
                 decode(repeat('aa', 31), 'hex'), 'text/plain', 'hello')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content, version) \
         VALUES (407, \
                 201, 2, \
                 302, 'msg-7', \
                 decode(repeat('aa', 32), 'hex'), 'text/plain', 'hello', 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO messages \
         (id, room_id, room_seq, sender_id, client_msg_id, request_hash, content_type, content, recalled_at) \
         VALUES (408, \
                 201, 2, \
                 302, 'msg-8', \
                 decode(repeat('aa', 32), 'hex'), 'text/plain', 'hello', now())",
    )
    .await;
    sqlx::query(
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES (201, 1, 'message.created', \
                 401, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid room event");
    expect_fail(
        &mut tx,
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES (201, 1, 'message.created', \
                 401, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES (201, 0, 'message.created', \
                 401, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES (201, 2, '', \
                 401, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO room_events \
         (room_id, change_seq, event_type, message_id, message_version) \
         VALUES (201, 2, 'message.created', \
                 401, 0)",
    )
    .await;
    sqlx::query(
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES (301, 1, \
                 201, 'room.added', 1, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid control event");
    expect_fail(
        &mut tx,
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES (302, 1, \
                 201, 'room.updated', 1, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES (302, 0, \
                 201, 'room.added', 1, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES (302, 1, \
                 201, 'room.added', 0, 1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES (302, 1, \
                 201, 'room.added', 1, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_control_events \
         (user_id, control_seq, room_id, event_type, membership_epoch, acl_version) \
         VALUES (301, 1, \
                 201, 'room.added', 1, 1)",
    )
    .await;
    sqlx::query(
        "INSERT INTO user_sync_counters (user_id, last_control_seq) \
         VALUES (301, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid control counter");
    expect_fail(
        &mut tx,
        "INSERT INTO user_sync_counters (user_id, last_control_seq) \
         VALUES (304, -1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_sync_counters (user_id, last_control_seq) \
         VALUES (301, 2)",
    )
    .await;

    // Contact tables: unordered pending uniqueness, shape checks and natural keys.
    sqlx::query(
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (601, 301, 302, 'hello', 'pending')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid pending friend request");
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (602, 302, 301, '', 'pending')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (603, 301, 301, '', 'pending')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (604, 301, 303, repeat('x', 201), 'pending')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests \
         (id, requester_id, target_id, message, status, resolved_at) \
         VALUES (605, 301, 303, '', 'pending', now())",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (606, 301, 303, '', 'accepted')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (607, 301, 303, '', 'blocked')",
    )
    .await;
    sqlx::query(
        "INSERT INTO friend_requests \
         (id, requester_id, target_id, message, status, resolved_at) \
         VALUES (608, 301, 303, '', 'accepted', now())",
    )
    .execute(&mut *tx)
    .await
    .expect("terminal request history is kept");
    sqlx::query(
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (609, 303, 301, 'again', 'pending')",
    )
    .execute(&mut *tx)
    .await
    .expect("terminal rows do not block a new pending request");
    expect_fail(
        &mut tx,
        "INSERT INTO friend_requests (id, requester_id, target_id, message, status) \
         VALUES (601, 303, 304, '', 'pending')",
    )
    .await;
    sqlx::query("INSERT INTO friendships (user_low, user_high) VALUES (10, 20)")
        .execute(&mut *tx)
        .await
        .expect("valid canonical friendship");
    expect_fail(
        &mut tx,
        "INSERT INTO friendships (user_low, user_high) VALUES (20, 10)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO friendships (user_low, user_high) VALUES (10, 20)",
    )
    .await;
    sqlx::query(
        "INSERT INTO contact_remarks (owner_id, friend_id, remark) \
         VALUES (301, 302, 'buddy')",
    )
    .execute(&mut *tx)
    .await
    .expect("valid private remark");
    expect_fail(
        &mut tx,
        "INSERT INTO contact_remarks (owner_id, friend_id, remark) \
         VALUES (301, 303, '')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO contact_remarks (owner_id, friend_id, remark) \
         VALUES (301, 303, repeat('x', 61))",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO contact_remarks (owner_id, friend_id, remark) \
         VALUES (301, 301, 'self')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO contact_remarks (owner_id, friend_id, remark) \
         VALUES (301, 302, 'duplicate')",
    )
    .await;
    sqlx::query("INSERT INTO user_blocks (owner_id, blocked_id) VALUES (301, 302)")
        .execute(&mut *tx)
        .await
        .expect("valid block row");
    expect_fail(
        &mut tx,
        "INSERT INTO user_blocks (owner_id, blocked_id) VALUES (301, 301)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_blocks (owner_id, blocked_id) VALUES (301, 302)",
    )
    .await;
    // 0010 group policy fields, member metadata and join request semantics.
    sqlx::query(
        "UPDATE rooms SET introduction = 'intro', ex = 'group-ex', group_type = 2, \
         need_verification = 2, look_member_info = 1, apply_member_friend = 1, \
         announcement_updated_at = now(), announcement_updated_by = 301 \
         WHERE id = 201",
    )
    .execute(&mut *tx)
    .await
    .expect("group rooms may carry 0010 policy/profile fields");
    for invalid in [
        "UPDATE rooms SET group_type = 1 WHERE id = 201",
        "UPDATE rooms SET need_verification = 3 WHERE id = 201",
        "UPDATE rooms SET look_member_info = 2 WHERE id = 201",
        "UPDATE rooms SET apply_member_friend = 2 WHERE id = 201",
        "UPDATE rooms SET introduction = repeat('x', 501) WHERE id = 201",
        "UPDATE rooms SET ex = repeat('x', 4097) WHERE id = 201",
        "UPDATE rooms SET announcement_updated_at = NULL WHERE id = 201",
        "UPDATE rooms SET announcement_updated_by = 0 WHERE id = 201",
        "UPDATE rooms SET introduction = 'direct intro' WHERE id = 202",
        "UPDATE rooms SET announcement_updated_at = now() WHERE id = 202",
    ] {
        expect_fail(&mut tx, invalid).await;
    }
    sqlx::query(
        "UPDATE room_members SET join_source = 'create', operator_user_id = 301, \
         group_nickname = 'Owner', member_ex = 'owner-ex', member_acl_version = 2 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
    )
    .execute(&mut *tx)
    .await
    .expect("owner member metadata update");
    sqlx::query(
        "UPDATE room_members SET join_source = 'invite', inviter_user_id = 301, \
         operator_user_id = 301, group_nickname = 'Admin', member_ex = 'admin-ex', \
         member_acl_version = 2 \
         WHERE room_id = 201 AND user_id = 303 AND membership_epoch = 1",
    )
    .execute(&mut *tx)
    .await
    .expect("invited member metadata update");
    for invalid in [
        "UPDATE room_members SET join_source = 'bogus' \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET join_source = 'invite', inviter_user_id = NULL \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET join_source = 'legacy', inviter_user_id = 301 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET group_nickname = repeat('x', 61) \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET member_ex = repeat('x', 4097) \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET member_acl_version = 0 \
         WHERE room_id = 201 AND user_id = 301 AND membership_epoch = 1",
        "UPDATE room_members SET inviter_user_id = 0 \
         WHERE room_id = 201 AND user_id = 303 AND membership_epoch = 1",
        "UPDATE room_members SET operator_user_id = 0 \
         WHERE room_id = 201 AND user_id = 303 AND membership_epoch = 1",
    ] {
        expect_fail(&mut tx, invalid).await;
    }
    sqlx::query(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, inviter_user_id) \
         VALUES (2001, 201, 305, 'please join', 'request', NULL), \
                (2002, 201, 306, 'invite please', 'invite', 301)",
    )
    .execute(&mut *tx)
    .await
    .expect("group join request and invite rows");
    sqlx::query(
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, status, handled_by, resolved_at) \
         VALUES (2003, 201, 307, 'accepted', 'request', 'accepted', 301, now()), \
                (2004, 201, 308, 'cancelled', 'request', 'cancelled', NULL, now())",
    )
    .execute(&mut *tx)
    .await
    .expect("terminal group join request rows");
    for invalid in [
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (2005, 201, 305, 'duplicate pending', 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, inviter_user_id) \
         VALUES (2006, 201, 309, 'bad source', 'request', 301)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (2007, 201, 310, 'invite without inviter', 'invite')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, status) \
         VALUES (2008, 201, 311, 'bad status', 'request', 'unknown')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, resolved_at) \
         VALUES (2009, 201, 312, 'pending resolved', 'request', now())",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, handled_by) \
         VALUES (2010, 201, 313, 'accepted unresolved', 'request', 301)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, resolved_at) \
         VALUES (2011, 201, 314, 'accepted without handler', 'request', now())",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, handled_by) \
         VALUES (2012, 201, 315, 'pending handler', 'request', 301)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source) \
         VALUES (2013, 201, 316, repeat('x', 201), 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, handle_message, join_source) \
         VALUES (2014, 201, 317, 'ok', repeat('x', 201), 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, ex, join_source) \
         VALUES (2015, 201, 318, 'ok', repeat('x', 4097), 'request')",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, inviter_user_id) \
         VALUES (2016, 201, 319, 'bad inviter', 'invite', 0)",
        "INSERT INTO group_join_requests \
         (id, room_id, user_id, message, join_source, handled_by, resolved_at) \
         VALUES (2017, 201, 320, 'bad handler', 'request', 0, now())",
        "DELETE FROM group_join_requests WHERE id = 2001",
    ] {
        expect_fail(&mut tx, invalid).await;
    }
    sqlx::query("UPDATE group_join_requests SET message = 'updated' WHERE id = 2001")
        .execute(&mut *tx)
        .await
        .expect("runtime may update a pending group request");
    // 0009 relationship query/incremental tables.
    sqlx::query("INSERT INTO relationship_versions (owner_id, change_seq) VALUES (301, 1)")
        .execute(&mut *tx)
        .await
        .expect("valid relationship version row");
    sqlx::query(
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (301, 1, 302, 'friend', 'insert', 'buddy', now()), \
                (302, 1, 303, 'block', 'insert', NULL, now())",
    )
    .execute(&mut *tx)
    .await
    .expect("valid relationship change rows");
    for invalid in [
        "INSERT INTO relationship_versions (owner_id, change_seq) VALUES (303, -1)",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 0, 304, 'friend', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 1, 303, 'friend', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 1, 304, 'friend', 'cancel', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 1, 304, 'block', 'update', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 1, 304, 'other', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 1, 304, 'block', 'insert', 'blocked remark', now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (303, 1, 304, 'friend', 'insert', repeat('x', 61), now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, remark, subject_created_at) \
         VALUES (301, 1, 304, 'friend', 'insert', NULL, now())",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change) \
         VALUES (304, 1, 305, 'friend', 'insert')",
        "UPDATE relationship_changes SET remark = 'changed' \
         WHERE owner_id = 301 AND change_seq = 1",
        "DELETE FROM relationship_changes WHERE owner_id = 301 AND change_seq = 1",
        "DELETE FROM relationship_versions WHERE owner_id = 301",
        "INSERT INTO relationship_versions (owner_id, change_seq) \
         VALUES ('not-a-bigint', 1)",
        "INSERT INTO relationship_changes \
         (owner_id, change_seq, target_id, relation, change, subject_created_at, unknown_column) \
         VALUES (305, 1, 306, 'friend', 'insert', now(), true)",
        "ALTER TABLE relationship_changes ADD COLUMN unexpected text",
    ] {
        expect_fail(&mut tx, invalid).await;
    }

    sqlx::query(
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (501, 'message.created', \
                 'message', 401, 1, 'trace-1', '{}'::jsonb)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid outbox event");
    let schema_version: i32 =
        sqlx::query_scalar("SELECT schema_version FROM outbox_events WHERE id = 501")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(schema_version, 2);
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, status) \
         VALUES (502, 'message.created', \
                 'message', 401, 1, 'trace-2', '{}'::jsonb, 'published')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, status) \
         VALUES (503, 'message.created', \
                 'message', 401, 1, 'trace-3', '{}'::jsonb, 'failed')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, status) \
         VALUES (504, 'message.created', \
                 'message', 401, 1, 'trace-4', '{}'::jsonb, 'sent')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (505, 'message.created', \
                 'user', 401, 1, 'trace-5', '{}'::jsonb)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (506, 'message.created', \
                 'message', 401, 0, 'trace-6', '{}'::jsonb)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (507, 'message.created', \
                 'message', 401, 1, '', '{}'::jsonb)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (508, repeat('x', 65), \
                 'message', 401, 1, 'trace-8', '{}'::jsonb)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, attempts) \
         VALUES (509, 'message.created', \
                 'message', 401, 1, 'trace-9', '{}'::jsonb, -1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload, claim_generation) \
         VALUES (510, 'message.created', \
                 'message', 401, 1, 'trace-10', '{}'::jsonb, -1)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (501, 'message.created', \
                 'message', 401, 1, 'trace-11', '{}'::jsonb)",
    )
    .await;
    // Sticker favorites: composite natural key, positive version, tombstone shape.
    sqlx::query(
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES (301, 9001, 1)",
    )
    .execute(&mut *tx)
    .await
    .expect("valid active favorite row");
    expect_fail(
        &mut tx,
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES (301, 9002, 0)",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_sticker_favorites \
         (user_id, file_id, favorite_version, saved_at, removed_at) \
         VALUES (302, 9003, 1, now(), now() - interval '1 second')",
    )
    .await;
    expect_fail(
        &mut tx,
        "INSERT INTO user_sticker_favorites (user_id, file_id, favorite_version) \
         VALUES (301, 9001, 2)",
    )
    .await;
    sqlx::query(
        "UPDATE user_sticker_favorites \
         SET removed_at = now(), favorite_version = 2 \
         WHERE user_id = 301 AND file_id = 9001",
    )
    .execute(&mut *tx)
    .await
    .expect("active favorite can be tombstoned with a higher version");
    expect_fail(
        &mut tx,
        "UPDATE user_sticker_favorites SET favorite_version = 0 \
         WHERE user_id = 301 AND file_id = 9001",
    )
    .await;
    expect_fail(
        &mut tx,
        "UPDATE user_sticker_favorites SET removed_at = saved_at - interval '1 second' \
         WHERE user_id = 301 AND file_id = 9001",
    )
    .await;
    // User aggregate Outbox is only allowed for the two favorite file events.
    sqlx::query(
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (520, 'file.reference.confirmed', \
                 'user', 301, 2, 'trace-user', '{}'::jsonb)",
    )
    .execute(&mut *tx)
    .await
    .expect("user aggregate file reference event is allowed");
    expect_fail(
        &mut tx,
        "INSERT INTO outbox_events \
         (id, event_type, aggregate_type, aggregate_id, aggregate_version, trace_id, payload) \
         VALUES (521, 'file.scope.released', \
                 'user', 301, 2, 'trace-user', '{}'::jsonb)",
    )
    .await;
    tx.rollback().await.unwrap();

    let ddl = sqlx::query("CREATE TABLE p1_collaboration_should_not_exist (id int)")
        .execute(&runtime)
        .await;
    assert!(ddl.is_err(), "runtime must not create tables");
    let truncate = sqlx::query("TRUNCATE friend_requests")
        .execute(&runtime)
        .await;
    assert!(
        truncate.is_err(),
        "runtime must not truncate contact tables"
    );
    let cross_url = runtime_url.replacen("/syncwave_collaboration", "/syncwave_identity", 1);
    assert_ne!(cross_url, runtime_url);
    let cross = tokio::time::timeout(
        Duration::from_secs(5),
        PgPoolOptions::new().max_connections(1).connect(&cross_url),
    )
    .await;
    assert!(
        matches!(cross, Ok(Err(_)) | Err(_)),
        "collaboration runtime must not connect to identity database"
    );
    runtime.close().await;
}
