use std::{env, net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MessageDescriptor, ServiceDescriptor};
use serde_json::json;
use syncwave_platform::SafeError;

use crate::{
    rooms::Rooms,
    signaling::{
        GrantVerifier, VideoGrant,
        livekit::{
            ListParticipantsRequest, ListParticipantsResponse, ListRoomsRequest, ListRoomsResponse,
            RoomParticipantIdentity,
        },
    },
};

const PROTOBUF: &str = "application/protobuf";
const JSON: &str = "application/json";
const BODY_LIMIT: usize = 64 * 1024;

#[derive(Clone)]
struct Service {
    grants: Arc<GrantVerifier>,
    rooms: Arc<Rooms>,
    descriptor: ServiceDescriptor,
}

enum Encoding {
    Protobuf,
    Json(MessageDescriptor),
}

impl Encoding {
    fn response(self, message: impl Message) -> Response {
        let payload = message.encode_to_vec();
        match self {
            Self::Protobuf => ([(header::CONTENT_TYPE, PROTOBUF)], payload).into_response(),
            Self::Json(descriptor) => {
                match DynamicMessage::decode(descriptor, payload.as_slice()) {
                    Ok(response) => Json(response).into_response(),
                    Err(_) => internal_error(),
                }
            }
        }
    }
}

pub(crate) async fn bind(
    rooms: Arc<Rooms>,
    media_key: &str,
    media_secret: &str,
    authority_token: &str,
) -> Result<Option<(tokio::net::TcpListener, Router)>, SafeError> {
    let bind = env::var_os("SYNCWAVE_SFU_ROOM_SERVICE_BIND");
    let issuer = env::var_os("SYNCWAVE_SFU_ROOM_SERVICE_API_KEY");
    let secret = env::var_os("SYNCWAVE_SFU_ROOM_SERVICE_API_SECRET");
    let invalid = || SafeError("invalid_sfu_room_service_config");
    let (bind, issuer, secret) = match (bind, issuer, secret) {
        (None, None, None) => return Ok(None),
        (Some(bind), Some(issuer), Some(secret)) => (bind, issuer, secret),
        _ => return Err(invalid()),
    };
    let address: SocketAddr = bind
        .to_str()
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())?;
    let issuer = issuer.into_string().map_err(|_| invalid())?;
    let secret = secret.to_str().ok_or_else(invalid)?;
    if !address.ip().is_loopback()
        || issuer == media_key
        || secret == media_secret
        || secret == authority_token
    {
        return Err(invalid());
    }
    let descriptor = DescriptorPool::decode(include_bytes!("../protocol/livekit.pb").as_slice())
        .ok()
        .and_then(|pool| pool.get_service_by_name("livekit.RoomService"))
        .ok_or(SafeError("sfu_room_service_descriptor_invalid"))?;
    let state = Service {
        grants: Arc::new(GrantVerifier::new(issuer, secret)?),
        rooms,
        descriptor,
    };
    let routes = Router::new()
        .route("/twirp/livekit.RoomService/ListRooms", post(list_rooms))
        .route(
            "/twirp/livekit.RoomService/ListParticipants",
            post(list_participants),
        )
        .route(
            "/twirp/livekit.RoomService/GetParticipant",
            post(get_participant),
        )
        .fallback(|| async {
            error(
                StatusCode::NOT_FOUND,
                "bad_route",
                "unknown RoomService method",
            )
        })
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|_| SafeError("sfu_room_service_bind_failed"))?;
    Ok(Some((listener, routes)))
}

async fn list_rooms(State(service): State<Service>, headers: HeaderMap, body: Bytes) -> Response {
    let (request, grant, encoding) =
        match service.request::<ListRoomsRequest>("ListRooms", &headers, body) {
            Ok(value) => value,
            Err(response) => return response,
        };
    if !grant.room_list {
        return unauthorized();
    }
    if request.names.len() > 256 || request.names.iter().any(|name| !valid_identifier(name)) {
        return malformed();
    }
    encoding.response(ListRoomsResponse {
        rooms: service.rooms.list(&request.names),
    })
}

async fn list_participants(
    State(service): State<Service>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (request, grant, encoding) =
        match service.request::<ListParticipantsRequest>("ListParticipants", &headers, body) {
            Ok(value) => value,
            Err(response) => return response,
        };
    if !grant.room_admin || request.room != grant.room {
        return unauthorized();
    }
    if !valid_identifier(&request.room) {
        return malformed();
    }
    encoding.response(ListParticipantsResponse {
        participants: service.rooms.participants(&request.room),
    })
}

async fn get_participant(
    State(service): State<Service>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (request, grant, encoding) =
        match service.request::<RoomParticipantIdentity>("GetParticipant", &headers, body) {
            Ok(value) => value,
            Err(response) => return response,
        };
    if !grant.room_admin || request.room != grant.room {
        return unauthorized();
    }
    if !valid_identifier(&request.room) || !valid_identifier(&request.identity) {
        return malformed();
    }
    match service.rooms.participant(&request.room, &request.identity) {
        Some(participant) => encoding.response(participant),
        None => error(StatusCode::NOT_FOUND, "not_found", "participant not found"),
    }
}

impl Service {
    fn request<T: Message + Default>(
        &self,
        method_name: &str,
        headers: &HeaderMap,
        body: Bytes,
    ) -> Result<(T, VideoGrant, Encoding), Response> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(unauthorized)?;
        let grant = self
            .grants
            .verify(token)
            .and_then(|claims| claims.video)
            .ok_or_else(unauthorized)?;
        let content_type = headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(str::trim)
            .ok_or_else(malformed)?;
        if content_type.eq_ignore_ascii_case(PROTOBUF) {
            let request = T::decode(body).map_err(|_| malformed())?;
            return Ok((request, grant, Encoding::Protobuf));
        }
        if !content_type.eq_ignore_ascii_case(JSON) {
            return Err(malformed());
        }

        let method = self
            .descriptor
            .methods()
            .find(|method| method.name() == method_name)
            .ok_or_else(internal_error)?;
        let mut deserializer = serde_json::Deserializer::from_slice(&body);
        let message = DynamicMessage::deserialize(method.input(), &mut deserializer)
            .map_err(|_| malformed())?;
        deserializer.end().map_err(|_| malformed())?;
        let request =
            T::decode(message.encode_to_vec().as_slice()).map_err(|_| internal_error())?;
        Ok((request, grant, Encoding::Json(method.output())))
    }
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
}

fn internal_error() -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "RoomService codec unavailable",
    )
}

fn malformed() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "malformed",
        "invalid RoomService request",
    )
}

fn unauthorized() -> Response {
    error(
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        "invalid RoomService credentials",
    )
}

fn error(status: StatusCode, code: &'static str, message: &'static str) -> Response {
    (status, Json(json!({ "code": code, "msg": message }))).into_response()
}
