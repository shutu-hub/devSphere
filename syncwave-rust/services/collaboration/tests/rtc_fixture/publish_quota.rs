use super::{
    add_room_member, attach_media_seat, isolated_media_command, issue_media, login_device,
    required, CandidateNode,
};
use axum::{http::StatusCode, Router};
use futures_util::{stream, StreamExt};
use reqwest::Client;
use sqlx::PgPool;
use syncwave_platform::id::IdGenerator;
use tokio::net::TcpListener;

pub(super) async fn verify(app: &Router, pool: &PgPool, ids: &IdGenerator, identity: &str) {
    let http = Client::builder().no_proxy().build().unwrap();
    let caller = required("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
    let actors = stream::iter(0..16)
        .map(|_| login_device(&http, identity, &caller))
        .buffered(4)
        .collect::<Vec<_>>()
        .await;
    let room = ids.next().unwrap();
    let call = ids.next().unwrap();
    sqlx::query(
        "INSERT INTO rooms (id,type,name,created_by) VALUES ($1,'group','RTC quota fixture',$2)",
    )
    .bind(room)
    .bind(actors[0].user)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO rtc_calls (id,room_id,initiator_user_id,media_kind,state,media_node_id,room_generation,connected_at) VALUES ($1,$2,$3,'video','active','p0-a',1,clock_timestamp())")
        .bind(call).bind(room).bind(actors[0].user).execute(pool).await.unwrap();
    for (index, actor) in actors.iter().enumerate() {
        add_room_member(
            pool,
            room,
            actor.user,
            1,
            if index == 0 { "owner" } else { "member" },
        )
        .await;
        attach_media_seat(pool, call, ids.next().unwrap(), actor).await;
    }
    let authority = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let authority_url = format!("http://{}", authority.local_addr().unwrap());
    let router = app.clone();
    let server = tokio::spawn(async move { axum::serve(authority, router).await.unwrap() });
    let mut candidate = CandidateNode::start(
        &required("SYNCWAVE_RTC_P0_CANDIDATE"),
        &authority_url,
        &required("SYNCWAVE_P0_NODE_A_TOKEN"),
    );
    candidate.ready(&http).await;
    let mut tokens = Vec::with_capacity(actors.len());
    for actor in &actors {
        let grant = issue_media(app, call, &actor.access).await;
        assert_eq!(grant.0, StatusCode::OK);
        tokens.push(grant.2["token"].as_str().unwrap().to_owned());
    }
    println!("rtc_quota_authoritative_seats={}", tokens.len());
    let port = candidate.port;
    let outcome = tokio::task::spawn_blocking(move || {
        let mut driver = isolated_media_command(required("SYNCWAVE_RTC_P0_CANDIDATE_DRIVER"));
        let test = match std::env::var_os("SYNCWAVE_RTC_MEDIA_LOAD_SOURCES") {
            Some(directory) => {
                driver.env("SYNCWAVE_RTC_MEDIA_LOAD_SOURCES", directory);
                "TestSyncwaveFullRoomSources"
            }
            None => "TestSyncwavePublishQuota",
        };
        driver
            .env("SYNCWAVE_RTC_P0_FIRST_PORT", port.to_string())
            .env(
                "SYNCWAVE_RTC_QUOTA_TOKENS",
                serde_json::to_string(&tokens).unwrap(),
            )
            .arg(format!("-test.run=^{test}$"))
            .args(["-test.timeout=90s", "-test.v"])
            .output()
            .expect("run the real Go media probe")
    })
    .await
    .unwrap();
    for line in String::from_utf8_lossy(&outcome.stdout).lines() {
        if line.starts_with("SYNCWAVE_RTC_QUOTA")
            || line.starts_with("SYNCWAVE_RTC_FULL_ROOM")
            || line.trim_start().starts_with("Error Trace:")
            || line.contains("a track over quota received a publication acknowledgment")
            || line.starts_with("--- FAIL:")
            || line.starts_with("--- PASS:")
        {
            println!("{line}");
        }
    }
    assert!(
        outcome.status.success(),
        "protected Go media probe failed"
    );
    server.abort();
}
