#![cfg(feature = "integration")]

use sqlx::{postgres::PgPoolOptions, PgPool};

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing real Social test environment: {name}"))
}

async fn pool() -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect(&required("SYNCWAVE_TEST_SOCIAL_POSTGRES_URL"))
        .await
        .expect("social runtime database")
}

#[tokio::test]
async fn social_schema_has_no_foreign_keys_and_owns_eight_tables() {
    let pool = pool().await;
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.tables \
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
           AND table_name <> '_sqlx_migrations'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        tables, 8,
        "Social owns moments, media, targets, privacy, likes, comments, covers, outbox"
    );
    let foreign_keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.table_constraints \
         WHERE constraint_schema = 'public' AND constraint_type = 'FOREIGN KEY'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(foreign_keys, 0);
    let runtime_grants: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT table_name::text FROM information_schema.role_table_grants \
         WHERE grantee = 'syncwave_social_runtime' AND table_schema = 'public' \
           AND privilege_type IN ('SELECT', 'INSERT', 'UPDATE', 'DELETE') \
         ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        runtime_grants,
        vec![
            "moment_comments",
            "moment_covers",
            "moment_likes",
            "moment_media",
            "moment_privacy",
            "moment_targets",
            "moments",
            "outbox_events",
        ]
    );
}

#[tokio::test]
async fn schema_constraints_reject_invalid_documents_and_accept_current_visibility() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let id = syncwave_platform::id::IdGenerator::new(syncwave_platform::id::IdNamespace::Test, 77)
        .unwrap()
        .next()
        .unwrap();
    sqlx::query(
        "INSERT INTO moments (id, author_id, client_moment_id, request_hash, content, visibility) \
         VALUES ($1, 301, 'schema-check', sha256('x'), '', 'private')",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .expect("private empty moment is valid");
    let bad = sqlx::query(
        "INSERT INTO moments (id, author_id, client_moment_id, request_hash, content, visibility) \
         VALUES ($1, 302, 'bad', sha256('x'), '', 'public')",
    )
    .bind(
        syncwave_platform::id::IdGenerator::new(syncwave_platform::id::IdNamespace::Test, 78)
            .unwrap()
            .next()
            .unwrap(),
    )
    .execute(&mut *tx)
    .await;
    assert!(
        bad.is_err(),
        "public visibility is not part of the final contract"
    );
    tx.rollback().await.unwrap();
}
