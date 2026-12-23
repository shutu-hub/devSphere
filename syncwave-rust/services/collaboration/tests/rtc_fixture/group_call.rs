use super::{
    call_api, call_command, call_state, id, media_status, required, CallApi, EndpointSession, NONCE,
};
use axum::http::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::PgPool;
use syncwave_platform::id::{random_correlation_id, SnowflakeId};

async fn incarnation(pool: &PgPool, call: SnowflakeId, user: SnowflakeId) -> (SnowflakeId, i64) {
    sqlx::query_as("SELECT participant_id,seat_generation FROM rtc_call_members WHERE call_id=$1 AND user_id=$2")
        .bind(call).bind(user).fetch_one(pool).await.unwrap()
}

async fn check_old_lease(
    app: &CallApi,
    pool: &PgPool,
    call: SnowflakeId,
    incarnation: (SnowflakeId, i64),
) -> bool {
    let node: String = sqlx::query_scalar("SELECT media_node_id FROM rtc_calls WHERE id=$1")
        .bind(call)
        .fetch_one(pool)
        .await
        .unwrap();
    let token = required(if node == "p0-a" {
        "SYNCWAVE_P0_NODE_A_TOKEN"
    } else {
        "SYNCWAVE_P0_NODE_B_TOKEN"
    });
    let response = app.http.post(format!("{}/internal/v1/rtc/lease-checks", app.base)).bearer_auth(token)
        .json(&json!({"nonce":NONCE,"checks":[{"call_id":call,"room_generation":1,"participant_id":incarnation.0,"seat_generation":incarnation.1}]}))
        .send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.json::<Value>().await.unwrap()["checks"][0]["allowed"]
        .as_bool()
        .unwrap()
}

pub(super) async fn verify(
    app: &CallApi,
    pool: &PgPool,
    room: SnowflakeId,
    actors: [&EndpointSession; 4],
) {
    let [host, member, other_device, late] = actors;
    let started = call_api(app, Method::POST, &format!("/v1/rooms/{room}/calls"), host,
        Some(json!({"command_id":random_correlation_id(),"media_kind":"video","invite_user_ids":[member.user]}))).await;
    assert_eq!(started.0, StatusCode::CREATED);
    let call = id(&started.1["call_id"]);
    assert_eq!(
        call_command(app, call, "accept", member).await.0,
        StatusCode::OK
    );
    let invite = format!("/v1/calls/{call}/invite");
    let request = json!({"command_id":random_correlation_id(),"invite_user_ids":[late.user]});
    assert_eq!(
        call_api(app, Method::POST, &invite, member, Some(request.clone()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let added = call_api(app, Method::POST, &invite, host, Some(request.clone())).await;
    println!("rtc_group_late_invite_http={}", added.0.as_u16());
    assert_eq!(added.0, StatusCode::OK);
    assert_eq!(
        call_api(app, Method::POST, &invite, host, Some(request)).await,
        added
    );
    let duplicate = call_api(
        app,
        Method::POST,
        &invite,
        host,
        Some(json!({"command_id":random_correlation_id(),"invite_user_ids":[late.user]})),
    )
    .await;
    assert_eq!(duplicate.0, StatusCode::CONFLICT);
    let roster = format!("/v1/calls/{call}/participants");
    for forbidden in [late, other_device] {
        assert_eq!(
            call_api(app, Method::GET, &roster, forbidden, None).await.0,
            StatusCode::FORBIDDEN
        );
    }
    let owner_view = call_api(app, Method::GET, &roster, host, None).await;
    assert_eq!(owner_view.0, StatusCode::OK);
    assert_eq!(owner_view.1["can_manage"], true);
    let items = owner_view.1["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert!(items
        .iter()
        .any(|row| row["user_id"] == json!(late.user) && row["state"] == "invited"));
    let caller_view = call_api(app, Method::GET, &roster, member, None).await;
    assert_eq!(caller_view.0, StatusCode::OK);
    assert_eq!(caller_view.1["can_manage"], false);
    assert_eq!(
        call_command(app, call, "accept", late).await.0,
        StatusCode::OK
    );
    assert_eq!(media_status(app, call, late).await, StatusCode::OK);
    let old = incarnation(pool, call, late.user).await;
    assert!(check_old_lease(app, pool, call, old).await);

    let remove = format!("/v1/calls/{call}/remove");
    let payload = json!({"command_id":random_correlation_id(),"user_id":late.user});
    assert_eq!(
        call_api(app, Method::POST, &remove, member, Some(payload.clone()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let removed = call_api(app, Method::POST, &remove, host, Some(payload.clone())).await;
    assert_eq!(removed.0, StatusCode::OK);
    assert_eq!(
        call_api(app, Method::POST, &remove, host, Some(payload)).await,
        removed
    );
    assert_eq!(
        call_state(app, call, late).await["my_seat"]["state"],
        "revoked"
    );
    assert_eq!(media_status(app, call, late).await, StatusCode::FORBIDDEN);
    assert!(!check_old_lease(app, pool, call, old).await);
    let present: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM room_members WHERE room_id=$1 AND user_id=$2 AND left_at IS NULL)")
        .bind(room).bind(late.user).fetch_one(pool).await.unwrap();
    assert!(present);

    assert_eq!(
        call_api(
            app,
            Method::POST,
            &invite,
            host,
            Some(json!({"command_id":random_correlation_id(),"invite_user_ids":[late.user]}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call_state(app, call, late).await["my_seat"]["on_this_device"],
        false
    );
    assert_eq!(
        call_command(app, call, "accept", late).await.0,
        StatusCode::OK
    );
    let new = incarnation(pool, call, late.user).await;
    assert_ne!(new.0, old.0);
    assert!(new.1 > old.1);
    assert!(!check_old_lease(app, pool, call, old).await);
    assert!(check_old_lease(app, pool, call, new).await);
    assert_eq!(call_command(app, call, "end", host).await.0, StatusCode::OK);
    println!("rtc_group_control=invite_replay,non_host_denied,device_binding,remove_without_room_kick,reinvite_epoch_fence");
}
