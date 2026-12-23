use crate::{
    identity::{AuthenticatedUser, IdentityClient, RtcSessionBinding},
    service::{parse_limit, ServiceError},
    sync::{begin_read_snapshot, SyncIdentity, SyncTokenCodec},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, QueryBuilder};
use std::collections::{BTreeMap, BTreeSet};
use syncwave_platform::{
    id::SnowflakeId,
    rtc_delivery::{self, CallScope, CallView, DeliveryProjection, DeliveryRequest, MySeat},
};

const ROOM_ACCESS: &str = " AND (r.type = 'group' OR EXISTS (
    SELECT 1 FROM room_pairs p
    JOIN friendships f ON f.user_low = p.user_low AND f.user_high = p.user_high
    JOIN room_members peer ON peer.room_id = p.room_id AND peer.left_at IS NULL
      AND peer.user_id = CASE WHEN p.user_low = rm.user_id THEN p.user_high ELSE p.user_low END
    WHERE p.room_id = r.id AND rm.user_id IN (p.user_low, p.user_high)
      AND NOT EXISTS (SELECT 1 FROM user_blocks b
        WHERE (b.owner_id, b.blocked_id) IN ((p.user_low, p.user_high), (p.user_high, p.user_low)))
))";

const ACTIVE_CALL: &str = " AND c.state IN ('ringing', 'joining', 'active')
  AND (c.state <> 'ringing' OR c.ring_deadline > statement_timestamp())
  AND m.state IN ('invited', 'joining', 'joined')
  AND (m.state = 'invited' OR (
     (m.media_deadline IS NULL OR m.media_deadline > statement_timestamp())
     AND EXISTS (SELECT 1 FROM rtc_user_slots s WHERE s.user_id = m.user_id AND s.call_id = c.id)
  ))
  AND (r.type <> 'direct' OR c.state = 'ringing' OR NOT EXISTS (
     SELECT 1 FROM rtc_call_members peer_seat WHERE peer_seat.call_id = c.id
       AND peer_seat.state IN ('joining', 'joined') AND peer_seat.media_deadline <= statement_timestamp()
  ))
  AND (r.type <> 'group' OR m.state <> 'invited' OR EXISTS (
     SELECT 1 FROM rtc_call_members occupant
     JOIN rtc_user_slots slot ON slot.user_id = occupant.user_id AND slot.call_id = occupant.call_id
     JOIN room_members member ON member.room_id = c.room_id AND member.user_id = occupant.user_id
       AND member.membership_epoch = occupant.membership_epoch AND member.left_at IS NULL
     WHERE occupant.call_id = c.id AND occupant.state IN ('joining', 'joined')
       AND (occupant.media_deadline IS NULL OR occupant.media_deadline > statement_timestamp())
  ))";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CallPageQuery {
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct CallPage {
    items: Vec<CallView>,
    next_cursor: Option<String>,
}

#[derive(Clone, sqlx::FromRow)]
struct CallViewRow {
    user_id: SnowflakeId,
    call_id: SnowflakeId,
    room_id: SnowflakeId,
    initiator_user_id: SnowflakeId,
    media_kind: String,
    state: String,
    version: i64,
    room_generation: i64,
    created_at: DateTime<Utc>,
    ring_deadline: Option<DateTime<Utc>>,
    connected_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
    end_reason: Option<String>,
    seat_state: String,
    media_state: Option<String>,
    session_id: Option<SnowflakeId>,
    device_id: Option<SnowflakeId>,
}

impl CallViewRow {
    fn into_view(self, actor: &AuthenticatedUser) -> CallView {
        self.into_device_view(actor.session_id, actor.device_id)
    }

    fn into_device_view(self, session_id: SnowflakeId, device_id: SnowflakeId) -> CallView {
        CallView {
            call_id: self.call_id,
            room_id: self.room_id,
            initiator_user_id: self.initiator_user_id,
            media_kind: self.media_kind,
            state: self.state,
            version: self.version,
            room_generation: self.room_generation,
            created_at: self.created_at,
            ring_deadline: self.ring_deadline,
            connected_at: self.connected_at,
            ended_at: self.ended_at,
            end_reason: self.end_reason,
            my_seat: MySeat {
                on_this_device: self.seat_state != "invited"
                    && self.session_id == Some(session_id)
                    && self.device_id == Some(device_id),
                state: self.seat_state,
                media_state: self.media_state,
            },
        }
    }
}

fn call_projection() -> QueryBuilder<'static, Postgres> {
    QueryBuilder::new(
        "SELECT m.user_id, c.id AS call_id, c.room_id, c.initiator_user_id, c.media_kind, c.state, c.version, c.room_generation,
                c.created_at, c.ring_deadline, c.connected_at, c.ended_at, c.end_reason,
                m.state AS seat_state, m.session_id, m.device_id,
                CASE WHEN m.state IN ('joining', 'joined') AND m.media_deadline <= statement_timestamp() THEN 'disconnected'
                     WHEN m.state = 'joining' THEN 'connecting'
                     WHEN m.state = 'joined' AND m.media_deadline IS NULL THEN 'connected'
                     WHEN m.state = 'joined' THEN 'reconnecting' END AS media_state",
    )
}

fn call_rows() -> QueryBuilder<'static, Postgres> {
    let mut sql = call_projection();
    sql.push(
        " FROM rtc_call_members m JOIN rtc_calls c ON c.id = m.call_id
         JOIN rooms r ON r.id = c.room_id AND r.status = 'active'
         JOIN room_members rm ON rm.room_id = c.room_id AND rm.user_id = m.user_id
           AND rm.membership_epoch = m.membership_epoch AND rm.left_at IS NULL
         WHERE TRUE",
    );
    sql
}

fn visible_calls(user: SnowflakeId) -> QueryBuilder<'static, Postgres> {
    let mut sql = call_rows();
    sql.push(" AND m.user_id = ")
        .push_bind(user)
        .push(ROOM_ACCESS);
    sql
}

fn delivery_rows(
    call: SnowflakeId,
    scope: CallScope,
) -> Result<QueryBuilder<'static, Postgres>, ServiceError> {
    if scope.min_version <= 0 {
        return Err(ServiceError::InvalidRequest);
    }
    let mut query = call_rows();
    query
        .push(ROOM_ACCESS)
        .push(" AND c.id = ")
        .push_bind(call)
        .push(" AND c.room_id = ")
        .push_bind(scope.room_id)
        .push(" AND c.version >= ")
        .push_bind(scope.min_version)
        .push(
            " AND (c.state = 'ended' OR m.state IN ('left','declined','missed','revoked') OR (TRUE",
        )
        .push(ACTIVE_CALL)
        .push("))");
    Ok(query)
}

pub(crate) async fn rtc_audience(
    pool: &PgPool,
    call: SnowflakeId,
    scope: CallScope,
) -> Result<Vec<SnowflakeId>, ServiceError> {
    let rows = delivery_rows(call, scope)?
        .push(" ORDER BY m.user_id LIMIT ")
        .push_bind(rtc_delivery::MAX_AUDIENCE as i64 + 1)
        .build_query_as::<CallViewRow>()
        .fetch_all(pool)
        .await?;
    if rows.len() > rtc_delivery::MAX_AUDIENCE {
        return Err(ServiceError::DependencyUnavailable);
    }
    Ok(rows.into_iter().map(|row| row.user_id).collect())
}

pub(crate) async fn rtc_delivery(
    pool: &PgPool,
    identity: &IdentityClient,
    call: SnowflakeId,
    request: DeliveryRequest,
) -> Result<Vec<DeliveryProjection>, ServiceError> {
    let mut query = delivery_rows(call, request.scope)?;
    if !(1..=rtc_delivery::MAX_TARGETS).contains(&request.targets.len()) {
        return Err(ServiceError::InvalidRequest);
    }
    let mut connections = BTreeSet::new();
    let mut bindings = BTreeMap::<SnowflakeId, RtcSessionBinding>::new();
    for target in &request.targets {
        if !connections.insert(target.connection_id)
            || target.platform.is_empty()
            || target.platform.len() > 128
        {
            return Err(ServiceError::InvalidRequest);
        }
        let binding = bindings
            .entry(target.session_id)
            .or_insert_with(|| RtcSessionBinding {
                user_id: target.user_id,
                device_id: target.device_id,
                session_id: target.session_id,
                platform: target.platform.clone(),
            });
        if binding.user_id != target.user_id
            || binding.device_id != target.device_id
            || binding.platform != target.platform
        {
            return Err(ServiceError::InvalidRequest);
        }
    }
    let bindings: Vec<_> = bindings.into_values().collect();
    let active = identity.active_rtc_sessions(&bindings).await?;
    let users: Vec<_> = bindings
        .iter()
        .filter(|binding| active.contains(&binding.session_id))
        .map(|binding| binding.user_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if users.is_empty() {
        return Ok(Vec::new());
    }
    let rows: BTreeMap<_, _> = query
        .push(" AND m.user_id = ANY(")
        .push_bind(users)
        .push(")")
        .build_query_as::<CallViewRow>()
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| (row.user_id, row))
        .collect();
    Ok(request
        .targets
        .into_iter()
        .filter(|target| active.contains(&target.session_id))
        .filter_map(|target| {
            rows.get(&target.user_id).map(|row| DeliveryProjection {
                connection_id: target.connection_id,
                call: row
                    .clone()
                    .into_device_view(target.session_id, target.device_id),
            })
        })
        .collect())
}

pub(crate) async fn get_call(
    pool: &PgPool,
    actor: &AuthenticatedUser,
    call: SnowflakeId,
) -> Result<Option<CallView>, ServiceError> {
    let row = visible_calls(actor.user_id)
        .push(" AND c.id = ")
        .push_bind(call)
        .build_query_as::<CallViewRow>()
        .fetch_optional(pool)
        .await?;
    if let Some(row) = row {
        return Ok(Some(row.into_view(actor)));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rtc_calls WHERE id = $1)")
        .bind(call)
        .fetch_one(pool)
        .await?;
    if exists {
        return Err(ServiceError::Forbidden);
    }
    Ok(None)
}

pub(crate) async fn page(
    pool: &PgPool,
    tokens: &SyncTokenCodec,
    actor: &AuthenticatedUser,
    history_room: Option<SnowflakeId>,
    page: CallPageQuery,
) -> Result<CallPage, ServiceError> {
    let limit = parse_limit(page.limit)?;
    let identity = SyncIdentity::from_authenticated(actor);
    let (room_scope, rows) = if let Some(room) = history_room {
        let mut snapshot = begin_read_snapshot(pool).await?;
        let mut authority = QueryBuilder::<Postgres>::new(
            "SELECT rm.membership_epoch FROM room_members rm JOIN rooms r ON r.id = rm.room_id
             WHERE r.status = 'active' AND rm.left_at IS NULL AND r.id = ",
        );
        let epoch: i64 = authority
            .push_bind(room)
            .push(" AND rm.user_id = ")
            .push_bind(actor.user_id)
            .push(ROOM_ACCESS)
            .build_query_scalar()
            .fetch_optional(&mut *snapshot)
            .await?
            .ok_or(ServiceError::Forbidden)?;
        let scope = Some((room, epoch));
        // Room and relationship visibility are fixed by the preceding read in this snapshot.
        // Use the room's history order, then look up the seat before taking a page.
        let mut sql = call_projection();
        sql.push(
            " FROM rtc_calls c JOIN LATERAL (
                SELECT user_id, state, session_id, device_id, media_deadline FROM rtc_call_members
                WHERE call_id = c.id AND user_id = ",
        )
        .push_bind(actor.user_id)
        .push(" AND membership_epoch = ")
        .push_bind(epoch)
        .push(" LIMIT 1) m ON TRUE WHERE c.state = 'ended' AND c.room_id = ")
        .push_bind(room);
        page_bounds(
            &mut sql,
            tokens,
            &identity,
            scope,
            page.cursor.as_deref(),
            "c.ended_at",
            limit,
        )?;
        let rows = sql
            .build_query_as::<CallViewRow>()
            .fetch_all(&mut *snapshot)
            .await?;
        snapshot.commit().await?;
        (scope, rows)
    } else {
        let mut sql = visible_calls(actor.user_id);
        sql.push(ACTIVE_CALL);
        page_bounds(
            &mut sql,
            tokens,
            &identity,
            None,
            page.cursor.as_deref(),
            "c.created_at",
            limit,
        )?;
        (
            None,
            sql.build_query_as::<CallViewRow>().fetch_all(pool).await?,
        )
    };

    let mut items: Vec<_> = rows.into_iter().map(|row| row.into_view(actor)).collect();
    let next_cursor = if items.len() > limit as usize {
        items.truncate(limit as usize);
        let last = items.last().ok_or(ServiceError::Internal)?;
        let timestamp = if history_room.is_some() {
            last.ended_at.ok_or(ServiceError::Internal)?
        } else {
            last.created_at
        };
        Some(
            tokens
                .sign_rtc_page(&identity, room_scope, timestamp, last.call_id)
                .map_err(|_| ServiceError::Internal)?,
        )
    } else {
        None
    };
    Ok(CallPage { items, next_cursor })
}

fn page_bounds(
    sql: &mut QueryBuilder<'static, Postgres>,
    tokens: &SyncTokenCodec,
    identity: &SyncIdentity,
    room_scope: Option<(SnowflakeId, i64)>,
    cursor: Option<&str>,
    timestamp_column: &'static str,
    limit: i64,
) -> Result<(), ServiceError> {
    if let Some(cursor) = cursor {
        let (timestamp, call) = tokens
            .verify_rtc_page(cursor, identity, room_scope)
            .map_err(|_| ServiceError::InvalidCursor)?;
        sql.push(" AND (")
            .push(timestamp_column)
            .push(", c.id) < (")
            .push_bind(timestamp)
            .push(", ")
            .push_bind(call)
            .push(")");
    }
    sql.push(" ORDER BY ")
        .push(timestamp_column)
        .push(" DESC, c.id DESC LIMIT ")
        .push_bind(limit + 1);
    Ok(())
}
