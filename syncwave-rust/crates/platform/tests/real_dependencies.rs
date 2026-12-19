use futures_util::StreamExt;
use sqlx::postgres::PgPoolOptions;
use std::{env, time::Duration};
use syncwave_platform::config::{PG_POOL_MAX, PROBE_TIMEOUT};

fn required(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| {
        panic!("missing integration environment: {name}; see README; this test is not skipped")
    })
}

async fn nats_fixture() -> async_nats::Client {
    async_nats::ConnectOptions::new()
        .user_and_password("fixture".into(), required("NATS_FIXTURE_PASSWORD"))
        .connection_timeout(PROBE_TIMEOUT)
        .request_timeout(Some(PROBE_TIMEOUT))
        .connect(required("SYNCWAVE_TEST_NATS_URL"))
        .await
        .expect("real fixture NATS connection must succeed")
}

#[tokio::test]
async fn postgres_metadata_cross_database_and_admin_denied_pool_bounded() {
    let urls = [
        required("SYNCWAVE_TEST_IDENTITY_POSTGRES_URL"),
        required("SYNCWAVE_TEST_COLLABORATION_POSTGRES_URL"),
    ];
    for (index, url) in urls.iter().enumerate() {
        let pool = PgPoolOptions::new()
            .max_connections(PG_POOL_MAX)
            .acquire_timeout(PROBE_TIMEOUT)
            .connect(url)
            .await
            .expect("own real PG connection");
        let expected = if index == 0 {
            ("syncwave_identity", "syncwave_identity_runtime")
        } else {
            ("syncwave_collaboration", "syncwave_collaboration_runtime")
        };
        for _ in 0..10 {
            let metadata: (String, String, bool, bool, bool) = sqlx::query_as("SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole FROM pg_roles WHERE rolname = current_user")
                .fetch_one(&pool).await.expect("real metadata query");
            assert_eq!((metadata.0.as_str(), metadata.1.as_str()), expected);
            assert_eq!((metadata.2, metadata.3, metadata.4), (false, false, false));
            let mut other = url::Url::parse(url).unwrap();
            other.set_path(if index == 0 {
                "/syncwave_collaboration"
            } else {
                "/syncwave_identity"
            });
            assert!(
                PgPoolOptions::new()
                    .acquire_timeout(PROBE_TIMEOUT)
                    .connect(other.as_str())
                    .await
                    .is_err(),
                "cross database CONNECT must be denied"
            );
        }
        for workers in [1, 5, 10] {
            let mut tasks = tokio::task::JoinSet::new();
            for _ in 0..workers {
                let pool = pool.clone();
                tasks.spawn(async move {
                    for _ in 0..20 {
                        assert_eq!(
                            sqlx::query_scalar::<_, i32>("SELECT 1")
                                .fetch_one(&pool)
                                .await
                                .unwrap(),
                            1
                        );
                    }
                });
            }
            while let Some(result) = tasks.join_next().await {
                result.unwrap();
            }
            assert!(pool.size() <= PG_POOL_MAX);
        }
        let held = pool.acquire().await.unwrap();
        drop(held);
        assert!(pool.num_idle() > 0);
        pool.close().await;
    }
}

#[tokio::test]
async fn redis_real_ping_ttl_and_wrong_credentials() {
    let raw = required("SYNCWAVE_TEST_REDIS_URL");
    let client = redis::Client::open(raw.as_str()).unwrap();
    let mut connection = client
        .get_multiplexed_async_connection()
        .await
        .expect("real Redis fixture connection");
    let prefix = format!(
        "syncwave:fixture:{}",
        syncwave_platform::id::random_correlation_id()
    );
    for number in 0..20 {
        assert_eq!(
            redis::cmd("PING")
                .query_async::<String>(&mut connection)
                .await
                .unwrap(),
            "PONG"
        );
        let key = format!("{prefix}:{number}");
        let value = format!("fixture-{number}");
        let reply: String = redis::cmd("SET")
            .arg(&key)
            .arg(&value)
            .arg("EX")
            .arg(30)
            .query_async(&mut connection)
            .await
            .unwrap();
        assert_eq!(reply, "OK");
        assert_eq!(
            redis::cmd("GET")
                .arg(&key)
                .query_async::<String>(&mut connection)
                .await
                .unwrap(),
            value
        );
        let ttl: i64 = redis::cmd("TTL")
            .arg(&key)
            .query_async(&mut connection)
            .await
            .unwrap();
        assert!((1..=30).contains(&ttl));
        assert_eq!(
            redis::cmd("DEL")
                .arg(&key)
                .query_async::<i64>(&mut connection)
                .await
                .unwrap(),
            1
        );
    }
    for password in ["wrongA", "wrongB", "wrongC"] {
        let mut invalid = url::Url::parse(&raw).unwrap();
        invalid.set_password(Some(password)).unwrap();
        assert!(redis::Client::open(invalid.as_str())
            .unwrap()
            .get_multiplexed_async_connection()
            .await
            .is_err());
    }
}

#[tokio::test]
async fn nats_real_core_delivery_and_wrong_credentials() {
    let client = nats_fixture().await;
    let subject = format!(
        "syncwave.fixture.core.{}",
        syncwave_platform::id::random_correlation_id()
    );
    let mut subscriber = client.subscribe(subject.clone()).await.unwrap();
    client.flush().await.unwrap();
    for number in 0..20 {
        let payload = format!("fixture-{number}");
        client
            .publish(subject.clone(), payload.clone().into())
            .await
            .unwrap();
        client.flush().await.unwrap();
        let message = tokio::time::timeout(PROBE_TIMEOUT, subscriber.next())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(message.payload.as_ref(), payload.as_bytes());
    }
    subscriber.unsubscribe().await.unwrap();
    for password in ["wrongA", "wrongB", "wrongC"] {
        assert!(async_nats::ConnectOptions::new()
            .user_and_password("fixture".into(), password.into())
            .connection_timeout(PROBE_TIMEOUT)
            .connect(required("SYNCWAVE_TEST_NATS_URL"))
            .await
            .is_err());
    }
}

#[tokio::test]
async fn jetstream_real_file_publish_ack_durable_consumption() {
    let client = nats_fixture().await;
    let js = async_nats::jetstream::new(client);
    let id = syncwave_platform::id::random_correlation_id();
    let name = format!("SYNCWAVE_FIXTURE_{id}");
    let subject = format!("syncwave.fixture.js.{id}");
    let stream = js
        .create_stream(async_nats::jetstream::stream::Config {
            name: name.clone(),
            subjects: vec![subject.clone()],
            storage: async_nats::jetstream::stream::StorageType::File,
            max_messages: 100,
            max_bytes: 1048576,
            max_age: Duration::from_secs(3600),
            ..Default::default()
        })
        .await
        .unwrap();
    for number in 0..20 {
        let ack = js
            .publish(subject.clone(), format!("fixture-{number}").into())
            .await
            .unwrap()
            .await
            .unwrap();
        assert_eq!(ack.stream, name);
        assert_eq!(ack.sequence, number + 1);
    }
    let consumer = stream
        .create_consumer(async_nats::jetstream::consumer::pull::Config {
            durable_name: Some("fixture_durable".into()),
            ack_policy: async_nats::jetstream::consumer::AckPolicy::Explicit,
            max_ack_pending: 20,
            ..Default::default()
        })
        .await
        .unwrap();
    let mut messages = consumer
        .fetch()
        .max_messages(20)
        .expires(Duration::from_secs(2))
        .messages()
        .await
        .unwrap();
    let mut count = 0;
    while let Some(message) = messages.next().await {
        let message = message.unwrap();
        assert_eq!(
            message.payload.as_ref(),
            format!("fixture-{count}").as_bytes()
        );
        message.double_ack().await.unwrap();
        count += 1;
    }
    assert_eq!(count, 20);
    // Only this randomly named fixture stream is removed, never account-wide cleanup.
    js.delete_stream(name).await.unwrap();
}

#[tokio::test]
async fn postgres_sql_error_cancel_and_saturation_return_usable_connections() {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_millis(300))
        .connect(&required("SYNCWAVE_TEST_IDENTITY_POSTGRES_URL"))
        .await
        .expect("real PG connection");
    let bad_sql = sqlx::query("SELECT * FROM syncwave_missing_table_for_pool_probe")
        .execute(&pool)
        .await;
    assert!(
        bad_sql.is_err(),
        "invalid SQL must fail without breaking the pool"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );

    let first = pool.acquire().await.expect("first connection");
    let second = pool.acquire().await.expect("second connection");
    assert!(
        pool.acquire().await.is_err(),
        "saturation must honor max_connections=2"
    );
    drop(first);
    drop(second);
    let returned = pool
        .acquire()
        .await
        .expect("connections must return after drop");
    drop(returned);

    let cancelled = tokio::time::timeout(
        Duration::from_millis(150),
        sqlx::query("SELECT pg_sleep(2)").execute(&pool),
    )
    .await;
    assert!(
        cancelled.is_err(),
        "controlled cancel must interrupt the concurrent probe"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert!(pool.size() <= 2);
    pool.close().await;
}
