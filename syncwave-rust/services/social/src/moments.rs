use crate::{
    error::ServiceError,
    files::{
        ReserveItem, VerifyInput, VerifyResponse, VerifyResultItem, MAX_REFERENCE_FILES_PER_CALL,
    },
    model::*,
    outbox::enqueue_file_reference_event,
    state::AppState,
    visibility::{self, MomentRow},
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::collections::{HashMap, HashSet};
use syncwave_platform::id::SnowflakeId;

const MAX_CONTENT_CHARS: usize = 2000;
const MAX_MEDIA: usize = 9;
const MAX_TARGETS: usize = 1000;
const MAX_PAGE_LIMIT: i64 = 50;
const DEFAULT_PAGE_LIMIT: i64 = 20;
const MAX_FILE_GRANT_ITEMS: usize = 50;

fn valid_client_moment_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

fn add_len_prefixed(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}

fn request_hash(input: &CreateMomentRequest, targets: &[SnowflakeId]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    add_len_prefixed(&mut hasher, "syncwave.moments.current");
    add_len_prefixed(&mut hasher, &input.content);
    hasher.update((input.media.len() as u64).to_be_bytes());
    for media in &input.media {
        add_len_prefixed(&mut hasher, &media.file_id.to_string());
        add_len_prefixed(&mut hasher, &media.kind);
    }
    add_len_prefixed(&mut hasher, input.visibility.as_str());
    hasher.update((targets.len() as u64).to_be_bytes());
    for target in targets {
        add_len_prefixed(&mut hasher, &target.to_string());
    }
    hasher.finalize().into()
}

pub fn parse_limit(raw: Option<i64>, default: i64, max: i64) -> Result<i64, ServiceError> {
    let limit = raw.unwrap_or(default);
    if !(1..=max).contains(&limit) {
        return Err(ServiceError::InvalidRequest);
    }
    Ok(limit)
}

fn validate_create(
    user_id: SnowflakeId,
    input: &CreateMomentRequest,
) -> Result<(Vec<SnowflakeId>, [u8; 32]), ServiceError> {
    if !valid_client_moment_id(&input.client_moment_id)
        || input.content.chars().count() > MAX_CONTENT_CHARS
        || input.media.len() > MAX_MEDIA
        || (input.content.is_empty() && input.media.is_empty())
    {
        return Err(ServiceError::InvalidRequest);
    }
    let mut file_ids = HashSet::with_capacity(input.media.len());
    let mut images = 0usize;
    let mut videos = 0usize;
    for media in &input.media {
        if !file_ids.insert(media.file_id) {
            return Err(ServiceError::InvalidRequest);
        }
        match media.kind.as_str() {
            "image" => images += 1,
            "video" => videos += 1,
            _ => return Err(ServiceError::InvalidRequest),
        }
    }
    if videos > 0 && (videos != 1 || images != 0) {
        return Err(ServiceError::InvalidRequest);
    }
    if images > MAX_MEDIA {
        return Err(ServiceError::InvalidRequest);
    }
    let mut targets = input.target_user_ids.clone().unwrap_or_default();
    match input.visibility {
        Visibility::Friends | Visibility::Private => {
            if !targets.is_empty() {
                return Err(ServiceError::InvalidAudience);
            }
        }
        Visibility::Selected | Visibility::Excluded => {
            if targets.is_empty() || targets.len() > MAX_TARGETS {
                return Err(ServiceError::InvalidAudience);
            }
        }
    }
    let mut seen = HashSet::with_capacity(targets.len());
    for target in &targets {
        if *target == user_id || !seen.insert(*target) {
            return Err(ServiceError::InvalidAudience);
        }
    }
    targets.sort();
    let hash = request_hash(input, &targets);
    Ok((targets, hash))
}

pub async fn create(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    input: CreateMomentRequest,
) -> Result<(MomentView, bool), ServiceError> {
    let (targets, hash) = validate_create(user.user_id, &input)?;
    if let Some(existing) =
        find_idempotent(&state.pool, user.user_id, &input.client_moment_id).await?
    {
        if existing.request_hash != hash {
            return Err(ServiceError::MomentConflict);
        }
        if existing.deleted_at.is_some() {
            return Err(ServiceError::MomentDeleted);
        }
        let mut view = load_one_view(&state.pool, user.user_id, existing.id).await?;
        view.likes_preview.clear();
        view.comments_preview.clear();
        return Ok((view, true));
    }
    if !targets.is_empty() {
        let flags = state
            .relationships
            .friend_status(user.user_id, &targets)
            .await
            .map_err(|_| {
                tracing::error!(code = "social_relationship_unavailable");
                ServiceError::DependencyUnavailable
            })?;
        if flags.iter().any(|is_friend| !*is_friend) {
            return Err(ServiceError::InvalidAudience);
        }
    }

    let moment_id = state
        .id_generator
        .next()
        .map_err(|_| ServiceError::Internal)?;
    for chunk in input.media.chunks(MAX_REFERENCE_FILES_PER_CALL) {
        let items: Vec<ReserveItem> = chunk
            .iter()
            .map(|media| ReserveItem {
                file_id: media.file_id,
                use_kind: media.kind.clone(),
            })
            .collect();
        state
            .files
            .reserve("moment", moment_id, 1, user.user_id, &items)
            .await?;
    }

    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    let inserted: Option<(DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
        "INSERT INTO moments \
         (id, author_id, client_moment_id, request_hash, content, visibility) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (author_id, client_moment_id) DO NOTHING \
         RETURNING created_at, updated_at",
    )
    .bind(moment_id)
    .bind(user.user_id)
    .bind(&input.client_moment_id)
    .bind(hash.as_slice())
    .bind(&input.content)
    .bind(input.visibility.as_str())
    .fetch_optional(&mut *tx)
    .await
    .map_err(crate::error::db_error)?;

    let Some((created_at, updated_at)) = inserted else {
        let existing = sqlx::query_as::<_, ExistingMoment>(
            "SELECT id, request_hash, deleted_at FROM moments \
             WHERE author_id = $1 AND client_moment_id = $2",
        )
        .bind(user.user_id)
        .bind(&input.client_moment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(crate::error::db_error)?
        .ok_or(ServiceError::Internal)?;
        tx.rollback().await.map_err(crate::error::db_error)?;
        if existing.request_hash != hash {
            return Err(ServiceError::MomentConflict);
        }
        if existing.deleted_at.is_some() {
            return Err(ServiceError::MomentDeleted);
        }
        let mut view = load_one_view(&state.pool, user.user_id, existing.id).await?;
        view.likes_preview.clear();
        view.comments_preview.clear();
        return Ok((view, true));
    };

    for (position, media) in input.media.iter().enumerate() {
        sqlx::query(
            "INSERT INTO moment_media (moment_id, position, file_id, kind) \
             VALUES ($1, $2, $3, $4)",
        )
        .bind(moment_id)
        .bind(position as i16)
        .bind(media.file_id)
        .bind(&media.kind)
        .execute(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
    }
    if !targets.is_empty() {
        sqlx::query(
            "INSERT INTO moment_targets (moment_id, target_user_id) \
             SELECT $1, unnest($2::bigint[])",
        )
        .bind(moment_id)
        .bind(&targets)
        .execute(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
    }
    let file_ids: Vec<SnowflakeId> = input.media.iter().map(|media| media.file_id).collect();
    enqueue_file_reference_event(
        &mut tx,
        &state.id_generator,
        "file.reference.confirmed",
        "moment",
        moment_id,
        1,
        "moment",
        moment_id,
        1,
        &file_ids,
    )
    .await?;
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok((
        MomentView {
            id: moment_id,
            author_id: user.user_id,
            content: input.content,
            visibility: input.visibility.as_str().to_string(),
            media: input
                .media
                .iter()
                .enumerate()
                .map(|(position, media)| MediaView {
                    file_id: media.file_id,
                    kind: media.kind.clone(),
                    position: position as i16,
                })
                .collect(),
            like_count: 0,
            comment_count: 0,
            viewer_liked: false,
            likes_preview: Vec::new(),
            comments_preview: Vec::new(),
            created_at,
            updated_at,
        },
        false,
    ))
}

#[derive(sqlx::FromRow)]
struct ExistingMoment {
    id: SnowflakeId,
    request_hash: Vec<u8>,
    deleted_at: Option<DateTime<Utc>>,
}

async fn find_idempotent(
    pool: &PgPool,
    author_id: SnowflakeId,
    client_moment_id: &str,
) -> Result<Option<ExistingMoment>, ServiceError> {
    sqlx::query_as::<_, ExistingMoment>(
        "SELECT id, request_hash, deleted_at FROM moments \
         WHERE author_id = $1 AND client_moment_id = $2",
    )
    .bind(author_id)
    .bind(client_moment_id)
    .fetch_optional(pool)
    .await
    .map_err(crate::error::db_error)
}

async fn load_one_view(
    pool: &PgPool,
    viewer_id: SnowflakeId,
    moment_id: SnowflakeId,
) -> Result<MomentView, ServiceError> {
    let row = sqlx::query_as::<_, MomentRow>(
        "SELECT id, author_id, content, visibility, like_count, comment_count, \
         created_at, updated_at, deleted_at FROM moments WHERE id = $1",
    )
    .bind(moment_id)
    .fetch_optional(pool)
    .await
    .map_err(crate::error::db_error)?
    .ok_or(ServiceError::MomentNotFound)?;
    let mut views = load_views(pool, viewer_id, vec![row]).await?;
    views.pop().ok_or(ServiceError::MomentNotFound)
}

async fn load_views(
    pool: &PgPool,
    viewer_id: SnowflakeId,
    rows: Vec<MomentRow>,
) -> Result<Vec<MomentView>, ServiceError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<SnowflakeId> = rows.iter().map(|row| row.id).collect();
    let media_rows: Vec<MediaRow> = sqlx::query_as(
        "SELECT moment_id, position, file_id, kind FROM moment_media \
         WHERE moment_id = ANY($1::bigint[]) ORDER BY moment_id, position",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(crate::error::db_error)?;
    let like_rows: Vec<LikeRow> = sqlx::query_as(
        "SELECT moment_id, user_id, created_at FROM ( \
           SELECT l.moment_id, l.user_id, l.created_at, \
                  row_number() OVER ( \
                    PARTITION BY l.moment_id ORDER BY l.created_at DESC, l.user_id DESC \
                  ) AS rn \
           FROM moment_likes l WHERE l.moment_id = ANY($1::bigint[]) \
         ) x WHERE rn <= 10 \
         ORDER BY x.moment_id, x.created_at DESC, x.user_id DESC",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(crate::error::db_error)?;
    let comment_rows: Vec<CommentPreviewRow> = sqlx::query_as(
        "SELECT moment_id, id, author_id, content, root_comment_id, \
                reply_to_comment_id, reply_to_user_id, created_at \
         FROM ( \
           SELECT c.moment_id, c.id, c.author_id, c.content, c.root_comment_id, \
                  c.reply_to_comment_id, c.reply_to_user_id, c.created_at, \
                  row_number() OVER ( \
                    PARTITION BY c.moment_id ORDER BY c.created_at DESC, c.id DESC \
                  ) AS rn \
           FROM moment_comments c \
           WHERE c.moment_id = ANY($1::bigint[]) AND c.deleted_at IS NULL \
         ) x WHERE rn <= 5 \
         ORDER BY x.moment_id, x.created_at ASC, x.id ASC",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(crate::error::db_error)?;
    let liked_ids: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT moment_id FROM moment_likes \
         WHERE user_id = $1 AND moment_id = ANY($2::bigint[])",
    )
    .bind(viewer_id)
    .bind(&ids)
    .fetch_all(pool)
    .await
    .map_err(crate::error::db_error)?;
    let mut media: HashMap<SnowflakeId, Vec<MediaView>> = HashMap::new();
    for row in media_rows {
        media.entry(row.moment_id).or_default().push(MediaView {
            file_id: row.file_id,
            kind: row.kind,
            position: row.position,
        });
    }
    let mut likes: HashMap<SnowflakeId, Vec<LikeView>> = HashMap::new();
    for row in like_rows {
        likes.entry(row.moment_id).or_default().push(LikeView {
            user_id: row.user_id,
            created_at: row.created_at,
        });
    }
    let mut comments: HashMap<SnowflakeId, Vec<CommentView>> = HashMap::new();
    for row in comment_rows {
        comments
            .entry(row.moment_id)
            .or_default()
            .push(CommentView {
                id: row.id,
                moment_id: row.moment_id,
                author_id: row.author_id,
                content: row.content,
                root_comment_id: row.root_comment_id,
                reply_to_comment_id: row.reply_to_comment_id,
                reply_to_user_id: row.reply_to_user_id,
                created_at: row.created_at,
            });
    }
    let liked: HashSet<SnowflakeId> = liked_ids.into_iter().collect();
    Ok(rows
        .into_iter()
        .map(|row| MomentView {
            id: row.id,
            author_id: row.author_id,
            content: row.content,
            visibility: row.visibility,
            media: media.remove(&row.id).unwrap_or_default(),
            like_count: row.like_count,
            comment_count: row.comment_count,
            viewer_liked: liked.contains(&row.id),
            likes_preview: likes.remove(&row.id).unwrap_or_default(),
            comments_preview: comments.remove(&row.id).unwrap_or_default(),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct MediaRow {
    moment_id: SnowflakeId,
    position: i16,
    file_id: SnowflakeId,
    kind: String,
}

#[derive(sqlx::FromRow)]
struct LikeRow {
    moment_id: SnowflakeId,
    user_id: SnowflakeId,
    created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct CommentPreviewRow {
    moment_id: SnowflakeId,
    id: SnowflakeId,
    author_id: SnowflakeId,
    content: String,
    root_comment_id: Option<SnowflakeId>,
    reply_to_comment_id: Option<SnowflakeId>,
    reply_to_user_id: Option<SnowflakeId>,
    created_at: DateTime<Utc>,
}

async fn feed_rows(
    pool: &PgPool,
    viewer_id: SnowflakeId,
    authors: &[SnowflakeId],
    cursor: Option<&crate::cursors::Cursor>,
    limit: i64,
) -> Result<Vec<MomentRow>, ServiceError> {
    let cursor_at = cursor.map(|c| c.after_at);
    let cursor_id = cursor.map(|c| c.after_id);
    sqlx::query_as::<_, MomentRow>(
        "SELECT m.id, m.author_id, m.content, m.visibility, m.like_count, \
                m.comment_count, m.created_at, m.updated_at, m.deleted_at \
         FROM moments m \
         WHERE m.deleted_at IS NULL \
           AND m.author_id = ANY($2::bigint[]) \
           AND ( \
             m.author_id = $1 \
             OR ( \
               m.visibility IN ('friends', 'selected', 'excluded') \
               AND NOT EXISTS ( \
                 SELECT 1 FROM moment_privacy p \
                 WHERE (p.owner_id = $1 AND p.target_id = m.author_id AND p.hide_their_moments) \
                    OR (p.owner_id = m.author_id AND p.target_id = $1 AND p.hide_my_moments) \
               ) \
               AND ( \
                 m.visibility = 'friends' \
                 OR (m.visibility = 'selected' AND EXISTS ( \
                   SELECT 1 FROM moment_targets t \
                   WHERE t.moment_id = m.id AND t.target_user_id = $1 \
                 )) \
                 OR (m.visibility = 'excluded' AND NOT EXISTS ( \
                   SELECT 1 FROM moment_targets t \
                   WHERE t.moment_id = m.id AND t.target_user_id = $1 \
                 )) \
               ) \
             ) \
           ) \
           AND ($3::timestamptz IS NULL \
                OR (m.created_at, m.id) < ($3::timestamptz, $4::bigint)) \
         ORDER BY m.created_at DESC, m.id DESC \
         LIMIT $5",
    )
    .bind(viewer_id)
    .bind(authors)
    .bind(cursor_at)
    .bind(cursor_id)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(crate::error::db_error)
}

async fn cover_file(
    pool: &PgPool,
    user_id: SnowflakeId,
) -> Result<Option<SnowflakeId>, ServiceError> {
    let row: Option<Option<SnowflakeId>> =
        sqlx::query_scalar("SELECT file_id FROM moment_covers WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await
            .map_err(crate::error::db_error)?;
    Ok(row.flatten())
}

async fn user_profile_allowed(
    state: &AppState,
    viewer_id: SnowflakeId,
    target_id: SnowflakeId,
) -> Result<bool, ServiceError> {
    if viewer_id == target_id {
        return Ok(true);
    }
    if !visibility::is_friend(state, viewer_id, target_id).await? {
        return Ok(false);
    }
    visibility::profile_privacy_allows(&state.pool, viewer_id, target_id).await
}

pub async fn feed(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    query: PageQuery,
) -> Result<FeedResponse, ServiceError> {
    let limit = parse_limit(query.limit, DEFAULT_PAGE_LIMIT, MAX_PAGE_LIMIT)?;
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| state.cursors.decode(raw, "feed", user.user_id, None))
        .transpose()?;
    let snapshot = state
        .relationships
        .friend_snapshot(user.user_id)
        .await
        .map_err(|_| {
            tracing::error!(code = "social_relationship_unavailable");
            ServiceError::DependencyUnavailable
        })?;
    let mut authors = snapshot.friend_ids;
    authors.push(user.user_id);
    authors.sort();
    authors.dedup();
    let mut rows = feed_rows(
        &state.pool,
        user.user_id,
        &authors,
        cursor.as_ref(),
        limit + 1,
    )
    .await?;
    let has_more = rows.len() as i64 > limit;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| {
                state
                    .cursors
                    .encode("feed", user.user_id, None, row.created_at, row.id)
            })
            .transpose()?
    } else {
        None
    };
    let items = load_views(&state.pool, user.user_id, rows).await?;
    Ok(FeedResponse {
        viewer_cover_file_id: cover_file(&state.pool, user.user_id).await?,
        items,
        next_cursor,
        has_more,
    })
}

pub async fn user_moments(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    target_id: SnowflakeId,
    query: PageQuery,
) -> Result<UserMomentsResponse, ServiceError> {
    let limit = parse_limit(query.limit, DEFAULT_PAGE_LIMIT, MAX_PAGE_LIMIT)?;
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| {
            state
                .cursors
                .decode(raw, "user", user.user_id, Some(target_id))
        })
        .transpose()?;
    if !user_profile_allowed(state, user.user_id, target_id).await? {
        return Err(ServiceError::ProfileNotFound);
    }
    let authors = vec![target_id];
    let mut rows = feed_rows(
        &state.pool,
        user.user_id,
        &authors,
        cursor.as_ref(),
        limit + 1,
    )
    .await?;
    let has_more = rows.len() as i64 > limit;
    if has_more {
        rows.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        rows.last()
            .map(|row| {
                state.cursors.encode(
                    "user",
                    user.user_id,
                    Some(target_id),
                    row.created_at,
                    row.id,
                )
            })
            .transpose()?
    } else {
        None
    };
    let items = load_views(&state.pool, user.user_id, rows).await?;
    Ok(UserMomentsResponse {
        user_id: target_id,
        cover_file_id: cover_file(&state.pool, target_id).await?,
        items,
        next_cursor,
        has_more,
    })
}

pub async fn get(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
) -> Result<MomentView, ServiceError> {
    let row = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    visibility::ensure_visible(state, user.user_id, &row).await?;
    let mut views = load_views(&state.pool, user.user_id, vec![row]).await?;
    views.pop().ok_or(ServiceError::MomentNotFound)
}

pub async fn delete(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    moment_id: SnowflakeId,
) -> Result<(), ServiceError> {
    let row = visibility::load_moment(&state.pool, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    if row.author_id != user.user_id {
        if row.deleted_at.is_some() {
            return Err(ServiceError::MomentNotFound);
        }
        visibility::ensure_visible(state, user.user_id, &row).await?;
        return Err(ServiceError::Forbidden);
    }
    if row.deleted_at.is_some() {
        return Ok(());
    }
    let mut tx = state.pool.begin().await.map_err(crate::error::db_error)?;
    let locked = visibility::lock_moment(&mut tx, moment_id)
        .await?
        .ok_or(ServiceError::MomentNotFound)?;
    if locked.deleted_at.is_some() {
        tx.commit().await.map_err(crate::error::db_error)?;
        return Ok(());
    }
    let file_ids: Vec<SnowflakeId> = sqlx::query_scalar(
        "SELECT file_id FROM moment_media WHERE moment_id = $1 ORDER BY position",
    )
    .bind(moment_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(crate::error::db_error)?;
    sqlx::query("UPDATE moments SET deleted_at = now(), updated_at = now() WHERE id = $1")
        .bind(moment_id)
        .execute(&mut *tx)
        .await
        .map_err(crate::error::db_error)?;
    enqueue_file_reference_event(
        &mut tx,
        &state.id_generator,
        "file.reference.released",
        "moment",
        moment_id,
        1,
        "moment",
        moment_id,
        1,
        &file_ids,
    )
    .await?;
    tx.commit().await.map_err(crate::error::db_error)?;
    Ok(())
}

enum GrantCandidate {
    Moment {
        file_id: SnowflakeId,
        row: MomentRow,
    },
    Cover {
        file_id: SnowflakeId,
        owner_id: SnowflakeId,
    },
}

pub async fn file_grants(
    state: &AppState,
    user: &crate::identity::AuthenticatedUser,
    input: FileGrantsInput,
) -> Result<FileGrantsResponse, ServiceError> {
    if input.items.is_empty() || input.items.len() > MAX_FILE_GRANT_ITEMS {
        return Err(ServiceError::InvalidRequest);
    }
    let mut seen = HashSet::with_capacity(input.items.len());
    for item in &input.items {
        if !seen.insert(item.file_id) {
            return Err(ServiceError::InvalidRequest);
        }
        match item.context.kind.as_str() {
            "moment" => {
                if item.context.moment_id.is_none() || item.context.user_id.is_some() {
                    return Err(ServiceError::InvalidRequest);
                }
            }
            "moment_cover" => {
                if item.context.user_id.is_none() || item.context.moment_id.is_some() {
                    return Err(ServiceError::InvalidRequest);
                }
            }
            _ => return Err(ServiceError::InvalidRequest),
        }
    }
    let moment_ids: Vec<SnowflakeId> = input
        .items
        .iter()
        .filter_map(|item| item.context.moment_id)
        .collect();
    let moments: HashMap<SnowflakeId, MomentRow> = if moment_ids.is_empty() {
        HashMap::new()
    } else {
        let rows = sqlx::query_as::<_, MomentRow>(
            "SELECT id, author_id, content, visibility, like_count, comment_count, \
             created_at, updated_at, deleted_at FROM moments \
             WHERE id = ANY($1::bigint[])",
        )
        .bind(&moment_ids)
        .fetch_all(&state.pool)
        .await
        .map_err(crate::error::db_error)?;
        rows.into_iter().map(|row| (row.id, row)).collect()
    };
    let media_pairs: HashSet<(SnowflakeId, SnowflakeId)> = if moment_ids.is_empty() {
        HashSet::new()
    } else {
        let rows: Vec<(SnowflakeId, SnowflakeId)> = sqlx::query_as(
            "SELECT moment_id, file_id FROM moment_media \
             WHERE moment_id = ANY($1::bigint[])",
        )
        .bind(&moment_ids)
        .fetch_all(&state.pool)
        .await
        .map_err(crate::error::db_error)?;
        rows.into_iter().collect()
    };
    let cover_owner_ids: Vec<SnowflakeId> = input
        .items
        .iter()
        .filter_map(|item| item.context.user_id)
        .collect();
    let covers: HashMap<SnowflakeId, Option<SnowflakeId>> = if cover_owner_ids.is_empty() {
        HashMap::new()
    } else {
        let rows: Vec<(SnowflakeId, Option<SnowflakeId>)> = sqlx::query_as(
            "SELECT user_id, file_id FROM moment_covers WHERE user_id = ANY($1::bigint[])",
        )
        .bind(&cover_owner_ids)
        .fetch_all(&state.pool)
        .await
        .map_err(crate::error::db_error)?;
        rows.into_iter().collect()
    };

    let mut candidates: Vec<GrantCandidate> = Vec::new();
    let mut people_to_check: HashSet<SnowflakeId> = HashSet::new();
    for item in &input.items {
        if let Some(moment_id) = item.context.moment_id {
            if !media_pairs.contains(&(moment_id, item.file_id)) {
                continue;
            }
            let Some(row) = moments.get(&moment_id) else {
                continue;
            };
            if row.deleted_at.is_some() {
                continue;
            }
            if row.author_id != user.user_id {
                people_to_check.insert(row.author_id);
            }
            candidates.push(GrantCandidate::Moment {
                file_id: item.file_id,
                row: row.clone(),
            });
        } else if let Some(owner_id) = item.context.user_id {
            let matches = covers
                .get(&owner_id)
                .and_then(|value| *value)
                .is_some_and(|file_id| file_id == item.file_id);
            if !matches {
                continue;
            }
            if owner_id != user.user_id {
                people_to_check.insert(owner_id);
            }
            candidates.push(GrantCandidate::Cover {
                file_id: item.file_id,
                owner_id,
            });
        }
    }

    let people: Vec<SnowflakeId> = people_to_check.into_iter().collect();
    let friend_flags: HashMap<SnowflakeId, bool> = if people.is_empty() {
        HashMap::new()
    } else {
        let flags = state
            .relationships
            .friend_status(user.user_id, &people)
            .await
            .map_err(|_| {
                tracing::error!(code = "social_relationship_unavailable");
                ServiceError::DependencyUnavailable
            })?;
        people.iter().copied().zip(flags).collect()
    };

    let now = Utc::now();
    let mut grants = Vec::new();
    for candidate in candidates {
        let file_id = match &candidate {
            GrantCandidate::Moment { file_id, .. } | GrantCandidate::Cover { file_id, .. } => {
                *file_id
            }
        };
        let allowed = match &candidate {
            GrantCandidate::Moment { row, .. } => {
                if row.author_id != user.user_id
                    && !friend_flags.get(&row.author_id).copied().unwrap_or(false)
                {
                    false
                } else {
                    visibility::local_visible(&state.pool, user.user_id, row).await?
                }
            }
            GrantCandidate::Cover { owner_id, .. } => {
                if *owner_id == user.user_id {
                    true
                } else if !friend_flags.get(owner_id).copied().unwrap_or(false) {
                    false
                } else {
                    visibility::profile_privacy_allows(&state.pool, user.user_id, *owner_id).await?
                }
            }
        };
        if !allowed {
            continue;
        }
        let grant = state
            .file_grants
            .sign(user.user_id, user.session_id, file_id, now)
            .map_err(|_| ServiceError::Internal)?;
        grants.push(grant);
    }
    Ok(FileGrantsResponse { grants })
}

pub async fn verify_file_references(
    state: &AppState,
    input: VerifyInput,
) -> Result<VerifyResponse, ServiceError> {
    if input.items.is_empty() || input.items.len() > 50 {
        tracing::warn!(
            code = "social_file_verify_invalid_request",
            reason = "shape"
        );
        return Err(ServiceError::InvalidRequest);
    }
    let mut items = Vec::with_capacity(input.items.len());
    for item in &input.items {
        if item.ref_version <= 0 || item.scope_id.is_some() {
            tracing::warn!(code = "social_file_verify_invalid_request", reason = "item");
            return Err(ServiceError::InvalidRequest);
        }
        let (active, current_version) = match item.ref_type.as_str() {
            "moment" => {
                let row: Option<(Option<DateTime<Utc>>, bool)> = sqlx::query_as(
                    "SELECT m.deleted_at, EXISTS ( \
                       SELECT 1 FROM moment_media mm \
                       WHERE mm.moment_id = m.id AND mm.file_id = $1 \
                     ) FROM moments m WHERE m.id = $2",
                )
                .bind(item.file_id)
                .bind(item.ref_id)
                .fetch_optional(&state.pool)
                .await
                .map_err(|error| {
                    tracing::error!(code = "social_file_verify_database_error");
                    crate::error::db_error(error)
                })?;
                let active =
                    row.is_some_and(|(deleted_at, has_file)| deleted_at.is_none() && has_file);
                (active && item.ref_version == 1, if active { 1 } else { 0 })
            }
            "moment_cover" => {
                let row: Option<(Option<SnowflakeId>, i64)> = sqlx::query_as(
                    "SELECT file_id, revision FROM moment_covers WHERE user_id = $1",
                )
                .bind(item.ref_id)
                .fetch_optional(&state.pool)
                .await
                .map_err(|error| {
                    tracing::error!(code = "social_file_verify_database_error");
                    crate::error::db_error(error)
                })?;
                match row {
                    Some((file_id, revision)) => (
                        file_id == Some(item.file_id) && revision == item.ref_version,
                        revision,
                    ),
                    None => (false, 0),
                }
            }
            _ => {
                tracing::warn!(
                    code = "social_file_verify_invalid_request",
                    reason = "ref_type"
                );
                return Err(ServiceError::InvalidRequest);
            }
        };
        items.push(VerifyResultItem {
            file_id: item.file_id,
            ref_type: item.ref_type.clone(),
            ref_id: item.ref_id,
            active,
            current_version,
        });
    }
    Ok(VerifyResponse { items })
}

pub async fn insert_cover(
    tx: &mut Transaction<'_, Postgres>,
    owner_id: SnowflakeId,
    file_id: SnowflakeId,
    revision: i64,
    generator: &syncwave_platform::id::IdGenerator,
) -> Result<(), ServiceError> {
    let old: Option<(Option<SnowflakeId>, i64)> =
        sqlx::query_as("SELECT file_id, revision FROM moment_covers WHERE user_id = $1 FOR UPDATE")
            .bind(owner_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(crate::error::db_error)?;
    sqlx::query(
        "INSERT INTO moment_covers (user_id, file_id, revision, updated_at) \
         VALUES ($1, $2, $3, now()) \
         ON CONFLICT (user_id) DO UPDATE \
         SET file_id = EXCLUDED.file_id, revision = EXCLUDED.revision, updated_at = now()",
    )
    .bind(owner_id)
    .bind(file_id)
    .bind(revision)
    .execute(&mut **tx)
    .await
    .map_err(crate::error::db_error)?;
    if let Some((Some(old_file), old_revision)) = old {
        enqueue_file_reference_event(
            tx,
            generator,
            "file.reference.released",
            "user",
            owner_id,
            old_revision,
            "moment_cover",
            owner_id,
            old_revision,
            &[old_file],
        )
        .await?;
    }
    enqueue_file_reference_event(
        tx,
        generator,
        "file.reference.confirmed",
        "user",
        owner_id,
        revision,
        "moment_cover",
        owner_id,
        revision,
        &[file_id],
    )
    .await?;
    Ok(())
}
