use crate::{
    config::FilesSettings,
    error::ServiceError,
    grants::{GrantError, GrantPurpose, GrantVerifier},
    identity::{AuthenticatedUser, IdentityCallError, IdentityClient},
    images::{self, Inspection},
    media, objects,
    s3::{S3Client, S3Error},
    store::{self, FileRow, FileView, NewUploadSession, UploadFinishState, UploadSessionRow},
};
use bytes::Bytes;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures_util::StreamExt;
use object_store::{buffered::BufWriter, ObjectStore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};
use subtle::ConstantTimeEq;
use syncwave_platform::{
    id::{IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;

pub const MAX_RESERVE_ITEMS: usize = 8;
pub const MAX_METADATA_ITEMS: usize = 50;
pub const IMAGE_DECODE_CONCURRENCY: usize = 2;
const MESSAGE_MAX_BYTES: u64 = 25 * 1024 * 1024;
const SMALL_MAX_BYTES: u64 = 5 * 1024 * 1024;
const WRITE_CHUNK_BYTES: usize = 5 * 1024 * 1024;
pub const MIN_PART_SIZE: u64 = 5 * 1024 * 1024;
pub const MAX_PART_SIZE: u64 = 25 * 1024 * 1024;
pub const UPLOAD_SESSION_TTL_HOURS: i64 = 24;
pub const UPLOAD_URL_MAX_TTL_SECONDS: i64 = 10 * 60;
pub const ACCESS_URL_MAX_TTL_SECONDS: i64 = 30;
pub const MAX_PART_NUMBERS: usize = 256;
pub const MAX_IDEMPOTENCY_KEY_BYTES: usize = 64;
pub const MAX_CONTENT_TYPE_BYTES: usize = 255;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadPurpose {
    Message,
    Sticker,
    RoomAvatar,
    Moment,
}

impl UploadPurpose {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "message" => Some(Self::Message),
            "sticker" => Some(Self::Sticker),
            "room_avatar" => Some(Self::RoomAvatar),
            "moment" => Some(Self::Moment),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Sticker => "sticker",
            Self::RoomAvatar => "room_avatar",
            Self::Moment => "moment",
        }
    }

    pub fn max_bytes(self) -> u64 {
        match self {
            Self::Message => MESSAGE_MAX_BYTES,
            Self::Sticker | Self::RoomAvatar => SMALL_MAX_BYTES,
            Self::Moment => MESSAGE_MAX_BYTES,
        }
    }

    pub fn max_parts(self) -> u64 {
        self.max_bytes().div_ceil(MIN_PART_SIZE)
    }

    pub fn part_plan(self, size: u64) -> Result<(u64, u32), ServiceError> {
        if size == 0 {
            return Err(ServiceError::FileEmpty);
        }
        if size > self.max_bytes() {
            return Err(ServiceError::PayloadTooLarge);
        }
        let max_parts = self.max_parts();
        let part_size = size.div_ceil(max_parts).clamp(MIN_PART_SIZE, MAX_PART_SIZE);
        let part_count =
            u32::try_from(size.div_ceil(part_size)).map_err(|_| ServiceError::InvalidRequest)?;
        Ok((part_size, part_count))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PartLimitView {
    pub purpose: String,
    pub max_file_bytes: u64,
    pub min_part_size: u64,
    pub max_part_size: u64,
    pub max_parts: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PartSizeView {
    pub purpose: String,
    pub size: u64,
    pub part_size: u64,
    pub part_count: u32,
    pub max_file_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UploadStateView {
    pub upload_id: SnowflakeId,
    pub file_id: SnowflakeId,
    pub purpose: String,
    pub mode: String,
    pub state: String,
    pub part_size: Option<u64>,
    pub part_count: Option<u32>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MultipartInitiateView {
    pub upload_id: SnowflakeId,
    pub file_id: SnowflakeId,
    pub purpose: String,
    pub mode: String,
    pub state: String,
    pub part_size: u64,
    pub part_count: u32,
    pub expires_at: DateTime<Utc>,
    pub max_file_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FormInitiateView {
    pub upload_id: SnowflakeId,
    pub file_id: SnowflakeId,
    pub state: String,
    pub method: String,
    pub url: String,
    pub fields: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
    pub max_file_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SignedPartView {
    pub part_number: i64,
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MultipartSignView {
    pub upload_id: SnowflakeId,
    pub parts: Vec<SignedPartView>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AccessUrlView {
    pub file_id: SnowflakeId,
    pub variant: String,
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartSizeRequest {
    pub purpose: String,
    pub size: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectInitiateRequest {
    pub purpose: String,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub content_type: Option<String>,
    pub idempotency_key: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultipartSignRequest {
    pub upload_id: SnowflakeId,
    pub part_numbers: Vec<i64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultipartPartInput {
    pub part_number: i64,
    pub etag: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultipartCompleteRequest {
    pub upload_id: SnowflakeId,
    pub parts: Vec<MultipartPartInput>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormCompleteRequest {
    pub upload_id: SnowflakeId,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessUrlRequest {
    pub file_id: SnowflakeId,
    #[serde(default)]
    pub variant: Option<String>,
}

#[derive(Debug)]
struct NormalizedInitiate {
    purpose: UploadPurpose,
    name: String,
    size: u64,
    idempotency_key: String,
    request_fingerprint: String,
    part_size: Option<u64>,
    part_count: Option<u32>,
}

enum SessionCreateOutcome {
    Created(UploadSessionRow),
    Existing(UploadSessionRow),
}

struct PendingUpload<'a> {
    upload_id: SnowflakeId,
    file_id: SnowflakeId,
    mode: &'a str,
    storage_upload_id: Option<&'a str>,
    expires_at: DateTime<Utc>,
}

struct StagedInspection {
    content_type: String,
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<i64>,
    thumbnail: Option<Vec<u8>>,
    moment_reencode: bool,
}

#[derive(Clone)]
pub struct FilesService {
    pub(crate) pool: PgPool,
    pub(crate) identity: IdentityClient,
    pub(crate) grants: Arc<GrantVerifier>,
    pub(crate) store: Arc<dyn ObjectStore>,
    pub(crate) s3: S3Client,
    pub(crate) collaboration_service_token: String,
    pub(crate) social_service_token: String,
    pub(crate) id_generator: IdGenerator,
    pub(crate) decode_semaphore: Arc<Semaphore>,
}

impl FilesService {
    pub fn new(
        pool: PgPool,
        settings: FilesSettings,
        store: Arc<dyn ObjectStore>,
    ) -> Result<Self, SafeError> {
        let id_generator = IdGenerator::new(IdNamespace::Files, settings.snowflake_instance_id)
            .map_err(|_| SafeError("files_id_generator_init_failed"))?;
        Self::with_generator(pool, settings, store, id_generator)
    }

    pub fn with_generator(
        pool: PgPool,
        settings: FilesSettings,
        store: Arc<dyn ObjectStore>,
        id_generator: IdGenerator,
    ) -> Result<Self, SafeError> {
        let identity = IdentityClient::new(
            &settings.identity_internal_url,
            &settings.identity_service_token,
        )?;
        let s3 = S3Client::new(&settings.s3)?;
        Ok(Self {
            pool,
            identity,
            grants: Arc::new(GrantVerifier::new(&settings.read_grant_secret)),
            store,
            s3,
            collaboration_service_token: settings.collaboration_service_token,
            social_service_token: settings.social_service_token,
            id_generator,
            decode_semaphore: Arc::new(Semaphore::new(IMAGE_DECODE_CONCURRENCY)),
        })
    }

    pub async fn authenticate(
        &self,
        access_token: &str,
    ) -> Result<AuthenticatedUser, ServiceError> {
        self.identity
            .verify_session(access_token)
            .await
            .map_err(identity_error)
    }

    fn authorize_read(
        &self,
        user: &AuthenticatedUser,
        row: &FileRow,
        raw_grant: Option<&str>,
    ) -> Result<(), ServiceError> {
        if row.state != "ready" {
            return Err(ServiceError::FileNotFound);
        }
        if row.bound_at.is_none() && row.owner_id == user.user_id {
            return Ok(());
        }
        let Some(raw) = raw_grant else {
            return Err(ServiceError::FileNotFound);
        };
        let now = Utc::now().timestamp();
        let grant = self
            .grants
            .verify(raw, user.user_id, user.session_id, row.id, now)
            .map_err(|error| match error {
                GrantError::Expired => ServiceError::FileGrantExpired,
                GrantError::Invalid => ServiceError::FileNotFound,
            })?;
        match grant.purpose {
            GrantPurpose::Message => {
                // The issuer has already checked message visibility; Files only
                // requires a ready file (stored facts, not the message content).
                if row.state != "ready" {
                    return Err(ServiceError::FileNotFound);
                }
            }
            GrantPurpose::RoomAvatar => {
                if row.purpose != "room_avatar" || !row.is_safe_bitmap() {
                    return Err(ServiceError::FileNotFound);
                }
            }
            GrantPurpose::StickerFavorite => {
                if !row.is_safe_bitmap() {
                    return Err(ServiceError::FileNotFound);
                }
            }
            GrantPurpose::Moment => {
                if row.purpose != "moment" {
                    return Err(ServiceError::FileNotFound);
                }
            }
        }
        Ok(())
    }

    pub async fn read_file(
        &self,
        user: &AuthenticatedUser,
        file_id: SnowflakeId,
        grant: Option<&str>,
    ) -> Result<FileRow, ServiceError> {
        let row = store::get_file(&self.pool, file_id)
            .await
            .map_err(db_error)?
            .ok_or(ServiceError::FileNotFound)?;
        self.authorize_read(user, &row, grant)?;
        Ok(row)
    }

    pub async fn single_view(
        &self,
        user: &AuthenticatedUser,
        file_id: SnowflakeId,
        grant: Option<&str>,
    ) -> Result<FileView, ServiceError> {
        Ok(self.read_file(user, file_id, grant).await?.view())
    }

    pub async fn metadata_batch(
        &self,
        user: &AuthenticatedUser,
        items: &[(SnowflakeId, Option<String>)],
    ) -> Result<Vec<FileView>, ServiceError> {
        if items.len() > MAX_METADATA_ITEMS {
            return Err(ServiceError::InvalidRequest);
        }
        let mut unique = Vec::new();
        for (file_id, _) in items {
            if !unique.contains(file_id) {
                unique.push(*file_id);
            }
        }
        let rows = store::get_files(&self.pool, &unique)
            .await
            .map_err(db_error)?;
        let by_id: HashMap<SnowflakeId, FileRow> =
            rows.into_iter().map(|row| (row.id, row)).collect();
        let mut views = Vec::new();
        for (file_id, grant) in items {
            let Some(row) = by_id.get(file_id) else {
                continue;
            };
            if self.authorize_read(user, row, grant.as_deref()).is_ok() {
                views.push(row.view());
            }
        }
        Ok(views)
    }

    /// Single-request streaming upload. The caller has authenticated the user
    /// and parsed/sanitized the display filename before calling.
    pub async fn upload<S>(
        &self,
        user: &AuthenticatedUser,
        purpose: &str,
        name: String,
        declared: u64,
        stream: S,
    ) -> Result<FileView, ServiceError>
    where
        S: futures_util::Stream<Item = Result<Bytes, BoxError>>,
    {
        let purpose = UploadPurpose::parse(purpose).ok_or(ServiceError::InvalidPurpose)?;
        if name.is_empty() || name.chars().count() > 200 {
            return Err(ServiceError::InvalidFilename);
        }
        if declared == 0 {
            return Err(ServiceError::FileEmpty);
        }
        if declared > purpose.max_bytes() {
            return Err(ServiceError::PayloadTooLarge);
        }
        let file_id = self
            .id_generator
            .next()
            .map_err(|_| ServiceError::Internal)?;
        store::insert_uploading(&self.pool, file_id, user.user_id, purpose.as_str(), &name)
            .await
            .map_err(db_error)?;
        let mut temp = match tempfile::NamedTempFile::new() {
            Ok(temp) => temp,
            Err(_) => {
                store::mark_upload_failed(&self.pool, file_id).await;
                return Err(ServiceError::Internal);
            }
        };
        let staging = objects::staging_path(file_id);
        let original = objects::original_path(file_id);
        let thumbnail = objects::thumbnail_path(file_id);
        let mut writer =
            BufWriter::with_capacity(self.store.clone(), staging.clone(), WRITE_CHUNK_BYTES)
                .with_max_concurrency(2);
        let mut stream = Box::pin(stream);
        let mut total: u64 = 0;
        let mut failure: Option<ServiceError> = None;
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => {
                    let next_total = total.saturating_add(chunk.len() as u64);
                    if next_total > declared {
                        failure = Some(ServiceError::InvalidRequest);
                        break;
                    }
                    if next_total > purpose.max_bytes() {
                        failure = Some(ServiceError::PayloadTooLarge);
                        break;
                    }
                    if std::io::Write::write_all(temp.as_file_mut(), &chunk).is_err() {
                        failure = Some(ServiceError::Internal);
                        break;
                    }
                    if writer.put(chunk).await.is_err() {
                        failure = Some(ServiceError::DependencyUnavailable);
                        break;
                    }
                    total = next_total;
                }
                Err(_) => {
                    failure = Some(ServiceError::InvalidRequest);
                    break;
                }
            }
        }
        let cleanup = |this: &FilesService,
                       staging: object_store::path::Path,
                       file_id: syncwave_platform::id::SnowflakeId| {
            let this = this.clone();
            async move {
                let _ = objects::delete_object(this.store.as_ref(), &staging).await;
                store::mark_upload_failed(&this.pool, file_id).await;
            }
        };
        if let Some(failure) = failure {
            let _ = writer.abort().await;
            cleanup(self, staging.clone(), file_id).await;
            tracing::warn!(
                code = "files_upload_aborted",
                file_id = %file_id,
                reason = upload_failure_code(failure)
            );
            return Err(failure);
        }
        if total != declared || total == 0 {
            let _ = writer.abort().await;
            cleanup(self, staging.clone(), file_id).await;
            return Err(ServiceError::InvalidRequest);
        }
        if std::io::Write::flush(temp.as_file_mut()).is_err() {
            let _ = writer.abort().await;
            cleanup(self, staging.clone(), file_id).await;
            return Err(ServiceError::Internal);
        }
        if writer.shutdown().await.is_err() {
            cleanup(self, staging.clone(), file_id).await;
            tracing::warn!(code = "files_upload_staging_failed", file_id = %file_id);
            return Err(ServiceError::DependencyUnavailable);
        }
        let path = temp.path().to_path_buf();
        let inspected = match self.inspect_staged_file(&path, purpose, &name).await {
            Ok(inspected) => inspected,
            Err(error) => {
                cleanup(self, staging.clone(), file_id).await;
                return Err(error);
            }
        };
        if inspected.moment_reencode {
            let reencode_path = path.clone();
            let reencoded =
                tokio::task::spawn_blocking(move || images::reencode_to_png(&reencode_path)).await;
            let bytes = match reencoded {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(_)) => {
                    cleanup(self, staging.clone(), file_id).await;
                    return Err(ServiceError::ImageInvalid);
                }
                Err(_) => {
                    cleanup(self, staging.clone(), file_id).await;
                    return Err(ServiceError::Internal);
                }
            };
            total = bytes.len() as u64;
            if objects::put_bytes(self.store.as_ref(), &staging, bytes)
                .await
                .is_err()
            {
                cleanup(self, staging.clone(), file_id).await;
                tracing::warn!(code = "files_moment_reencode_store_failed", file_id = %file_id);
                return Err(ServiceError::DependencyUnavailable);
            }
        }
        if objects::copy_object(self.store.as_ref(), &staging, &original)
            .await
            .is_err()
        {
            cleanup(self, staging.clone(), file_id).await;
            tracing::warn!(code = "files_upload_finalize_copy_failed", file_id = %file_id);
            return Err(ServiceError::DependencyUnavailable);
        }
        if objects::delete_object(self.store.as_ref(), &staging)
            .await
            .is_err()
        {
            tracing::warn!(code = "files_staging_cleanup_failed", file_id = %file_id);
        }
        let has_thumbnail = self.store_thumbnail(file_id, inspected.thumbnail).await;
        let (content_type, width, height, duration_ms) = (
            inspected.content_type,
            inspected.width,
            inspected.height,
            inspected.duration_ms,
        );
        match store::finalize_upload(
            &self.pool,
            file_id,
            &content_type,
            total as i64,
            width,
            height,
            duration_ms,
            has_thumbnail,
        )
        .await
        {
            Ok(true) => {}
            Ok(false) => {
                let _ = objects::delete_object(self.store.as_ref(), &original).await;
                let _ = objects::delete_object(self.store.as_ref(), &thumbnail).await;
                let _ = objects::delete_object(self.store.as_ref(), &staging).await;
                store::mark_upload_failed(&self.pool, file_id).await;
                return Err(ServiceError::Internal);
            }
            Err(error) => {
                let _ = objects::delete_object(self.store.as_ref(), &original).await;
                let _ = objects::delete_object(self.store.as_ref(), &thumbnail).await;
                let _ = objects::delete_object(self.store.as_ref(), &staging).await;
                store::mark_upload_failed(&self.pool, file_id).await;
                return Err(db_error(error));
            }
        }
        temp.close().ok();
        Ok(FileView {
            id: file_id,
            name,
            content_type,
            size: total as i64,
            width,
            height,
            duration_ms,
            has_thumbnail,
        })
    }

    fn next_id(&self) -> Result<SnowflakeId, ServiceError> {
        self.id_generator.next().map_err(|_| ServiceError::Internal)
    }

    pub fn object_part_limit(&self, purpose: &str) -> Result<PartLimitView, ServiceError> {
        let purpose = UploadPurpose::parse(purpose).ok_or(ServiceError::InvalidPurpose)?;
        Ok(PartLimitView {
            purpose: purpose.as_str().to_string(),
            max_file_bytes: purpose.max_bytes(),
            min_part_size: MIN_PART_SIZE,
            max_part_size: MAX_PART_SIZE,
            max_parts: purpose.max_parts(),
        })
    }

    pub fn object_part_size(
        &self,
        request: &PartSizeRequest,
    ) -> Result<PartSizeView, ServiceError> {
        let purpose = UploadPurpose::parse(&request.purpose).ok_or(ServiceError::InvalidPurpose)?;
        let (part_size, part_count) = purpose.part_plan(request.size)?;
        Ok(PartSizeView {
            purpose: purpose.as_str().to_string(),
            size: request.size,
            part_size,
            part_count,
            max_file_bytes: purpose.max_bytes(),
        })
    }

    async fn load_owned_upload(
        &self,
        user: &AuthenticatedUser,
        upload_id: SnowflakeId,
    ) -> Result<UploadSessionRow, ServiceError> {
        match store::get_upload_session(&self.pool, upload_id)
            .await
            .map_err(db_error)?
        {
            Some(session) if session.owner_id == user.user_id => Ok(session),
            _ => Err(ServiceError::UploadNotFound),
        }
    }

    async fn upload_file_row(
        &self,
        session: &UploadSessionRow,
        user: &AuthenticatedUser,
    ) -> Result<FileRow, ServiceError> {
        let file = store::get_file(&self.pool, session.file_id)
            .await
            .map_err(db_error)?
            .ok_or(ServiceError::UploadNotFound)?;
        if file.owner_id != user.user_id {
            return Err(ServiceError::UploadNotFound);
        }
        Ok(file)
    }

    async fn completed_upload_view(
        &self,
        session: &UploadSessionRow,
        user: &AuthenticatedUser,
    ) -> Result<FileView, ServiceError> {
        let file = self.upload_file_row(session, user).await?;
        if file.state != "ready" {
            return Err(ServiceError::UploadStateConflict);
        }
        Ok(file.view())
    }

    async fn create_upload_session(
        &self,
        user: &AuthenticatedUser,
        normalized: &NormalizedInitiate,
        pending: PendingUpload<'_>,
    ) -> Result<SessionCreateOutcome, ServiceError> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        if let Some(existing) = store::lock_upload_session_by_owner_key(
            &mut tx,
            user.user_id,
            &normalized.idempotency_key,
        )
        .await
        .map_err(db_error)?
        {
            tx.rollback().await.map_err(db_error)?;
            return Ok(SessionCreateOutcome::Existing(existing));
        }
        store::insert_uploading_in_tx(
            &mut tx,
            pending.file_id,
            user.user_id,
            normalized.purpose.as_str(),
            &normalized.name,
        )
        .await
        .map_err(db_error)?;
        let inserted = store::insert_upload_session(
            &mut tx,
            &NewUploadSession {
                upload_id: pending.upload_id,
                file_id: pending.file_id,
                owner_id: user.user_id,
                purpose: normalized.purpose.as_str(),
                mode: pending.mode,
                idempotency_key: &normalized.idempotency_key,
                request_fingerprint: &normalized.request_fingerprint,
                storage_upload_id: pending.storage_upload_id,
                declared_size: i64::try_from(normalized.size)
                    .map_err(|_| ServiceError::InvalidRequest)?,
                part_size: normalized
                    .part_size
                    .map(i64::try_from)
                    .transpose()
                    .map_err(|_| ServiceError::Internal)?,
                part_count: normalized
                    .part_count
                    .map(i32::try_from)
                    .transpose()
                    .map_err(|_| ServiceError::Internal)?,
                expires_at: pending.expires_at,
            },
        )
        .await;
        if let Err(error) = inserted {
            let unique = is_unique_violation(&error);
            let _ = tx.rollback().await;
            if unique {
                let existing = store::get_upload_session_by_owner_key(
                    &self.pool,
                    user.user_id,
                    &normalized.idempotency_key,
                )
                .await
                .map_err(db_error)?
                .ok_or(ServiceError::Internal)?;
                return Ok(SessionCreateOutcome::Existing(existing));
            }
            return Err(db_error(error));
        }
        tx.commit().await.map_err(db_error)?;
        let created = store::get_upload_session(&self.pool, pending.upload_id)
            .await
            .map_err(db_error)?
            .ok_or(ServiceError::Internal)?;
        Ok(SessionCreateOutcome::Created(created))
    }

    async fn abort_duplicate_multipart(
        &self,
        key: &str,
        storage_upload_id: &str,
        upload_id: SnowflakeId,
    ) {
        if self
            .s3
            .abort_multipart(key, storage_upload_id)
            .await
            .is_err()
        {
            tracing::warn!(
                code = "files_upload_abort_uncommitted_failed",
                upload_id = %upload_id
            );
        }
    }

    pub async fn object_multipart_initiate(
        &self,
        user: &AuthenticatedUser,
        request: ObjectInitiateRequest,
    ) -> Result<MultipartInitiateView, ServiceError> {
        let normalized = normalize_initiate_request("multipart", request)?;
        if let Some(existing) = store::get_upload_session_by_owner_key(
            &self.pool,
            user.user_id,
            &normalized.idempotency_key,
        )
        .await
        .map_err(db_error)?
        {
            return multipart_existing_view(&existing, &normalized.request_fingerprint);
        }
        let upload_id = self.next_id()?;
        let file_id = self.next_id()?;
        let key = objects::staging_key(file_id);
        let storage_upload_id = match self.s3.initiate_multipart(&key).await {
            Ok(upload_id) => upload_id,
            Err(_) => {
                tracing::warn!(code = "files_upload_initiate_failed");
                return Err(ServiceError::DependencyUnavailable);
            }
        };
        let expires_at = Utc::now() + ChronoDuration::hours(UPLOAD_SESSION_TTL_HOURS);
        let outcome = self
            .create_upload_session(
                user,
                &normalized,
                PendingUpload {
                    upload_id,
                    file_id,
                    mode: "multipart",
                    storage_upload_id: Some(&storage_upload_id),
                    expires_at,
                },
            )
            .await;
        match outcome {
            Ok(SessionCreateOutcome::Created(row)) => multipart_initiate_view(&row),
            Ok(SessionCreateOutcome::Existing(row)) => {
                self.abort_duplicate_multipart(&key, &storage_upload_id, upload_id)
                    .await;
                multipart_existing_view(&row, &normalized.request_fingerprint)
            }
            Err(error) => {
                self.abort_duplicate_multipart(&key, &storage_upload_id, upload_id)
                    .await;
                Err(error)
            }
        }
    }

    pub async fn object_form_initiate(
        &self,
        user: &AuthenticatedUser,
        request: ObjectInitiateRequest,
    ) -> Result<FormInitiateView, ServiceError> {
        let normalized = normalize_initiate_request("form", request)?;
        if let Some(existing) = store::get_upload_session_by_owner_key(
            &self.pool,
            user.user_id,
            &normalized.idempotency_key,
        )
        .await
        .map_err(db_error)?
        {
            return self.form_view(&existing, &normalized.request_fingerprint);
        }
        let upload_id = self.next_id()?;
        let file_id = self.next_id()?;
        let expires_at = Utc::now() + ChronoDuration::hours(UPLOAD_SESSION_TTL_HOURS);
        let outcome = self
            .create_upload_session(
                user,
                &normalized,
                PendingUpload {
                    upload_id,
                    file_id,
                    mode: "form",
                    storage_upload_id: None,
                    expires_at,
                },
            )
            .await?;
        let row = match outcome {
            SessionCreateOutcome::Created(row) | SessionCreateOutcome::Existing(row) => row,
        };
        self.form_view(&row, &normalized.request_fingerprint)
    }

    fn form_view(
        &self,
        row: &UploadSessionRow,
        fingerprint: &str,
    ) -> Result<FormInitiateView, ServiceError> {
        if row.request_fingerprint != fingerprint || row.mode != "form" {
            return Err(ServiceError::UploadIdempotencyConflict);
        }
        let now = Utc::now();
        let state = effective_upload_state(&row.state, row.expires_at, now);
        if state == "expired" {
            return Err(ServiceError::UploadExpired);
        }
        if state != "open" {
            return Err(ServiceError::UploadStateConflict);
        }
        let purpose = UploadPurpose::parse(&row.purpose).ok_or(ServiceError::Internal)?;
        let remaining = (row.expires_at - now).num_seconds();
        if remaining <= 0 {
            return Err(ServiceError::UploadExpired);
        }
        let ttl = remaining.min(UPLOAD_URL_MAX_TTL_SECONDS) as u64;
        let declared_size = u64::try_from(row.declared_size).map_err(|_| ServiceError::Internal)?;
        let form = self
            .s3
            .presigned_form(&objects::staging_key(row.file_id), declared_size, now, ttl)
            .map_err(|_| ServiceError::Internal)?;
        Ok(FormInitiateView {
            upload_id: row.upload_id,
            file_id: row.file_id,
            state: "open".to_string(),
            method: "POST".to_string(),
            url: form.url,
            fields: form.fields,
            expires_at: form.expires_at,
            max_file_bytes: purpose.max_bytes(),
        })
    }

    pub async fn object_multipart_sign(
        &self,
        user: &AuthenticatedUser,
        request: MultipartSignRequest,
    ) -> Result<MultipartSignView, ServiceError> {
        let session = self.load_owned_upload(user, request.upload_id).await?;
        if session.mode != "multipart" {
            return Err(ServiceError::UploadStateConflict);
        }
        let now = Utc::now();
        let state = effective_upload_state(&session.state, session.expires_at, now);
        if state == "expired" {
            return Err(ServiceError::UploadExpired);
        }
        if state != "open" {
            return Err(ServiceError::UploadStateConflict);
        }
        let part_count = i64::from(session.part_count.ok_or(ServiceError::Internal)?);
        if request.part_numbers.is_empty() || request.part_numbers.len() > MAX_PART_NUMBERS {
            return Err(ServiceError::InvalidRequest);
        }
        let mut unique = BTreeSet::new();
        for number in &request.part_numbers {
            if *number < 1 || *number > part_count || !unique.insert(*number) {
                return Err(ServiceError::InvalidRequest);
            }
        }
        let remaining = (session.expires_at - now).num_seconds();
        if remaining <= 0 {
            return Err(ServiceError::UploadExpired);
        }
        let ttl = remaining.min(UPLOAD_URL_MAX_TTL_SECONDS) as u64;
        let expires_at = now + ChronoDuration::seconds(ttl as i64);
        let storage_upload_id = session
            .storage_upload_id
            .as_deref()
            .ok_or(ServiceError::Internal)?;
        let key = objects::staging_key(session.file_id);
        let mut parts = Vec::with_capacity(request.part_numbers.len());
        for number in request.part_numbers {
            let url = self
                .s3
                .presigned_put_part(&key, storage_upload_id, number, now, ttl)
                .map_err(|_| ServiceError::Internal)?;
            parts.push(SignedPartView {
                part_number: number,
                method: "PUT".to_string(),
                url: url.to_string(),
                headers: BTreeMap::new(),
                expires_at,
            });
        }
        Ok(MultipartSignView {
            upload_id: session.upload_id,
            parts,
            expires_at,
        })
    }

    pub async fn object_multipart_complete(
        &self,
        user: &AuthenticatedUser,
        request: MultipartCompleteRequest,
    ) -> Result<FileView, ServiceError> {
        let session = self.load_owned_upload(user, request.upload_id).await?;
        if session.mode != "multipart" {
            return Err(ServiceError::UploadStateConflict);
        }
        if session.state == "completed" {
            return self.completed_upload_view(&session, user).await;
        }
        let now = Utc::now();
        let state = effective_upload_state(&session.state, session.expires_at, now);
        if state == "expired" {
            return Err(ServiceError::UploadExpired);
        }
        if state != "open" {
            return Err(ServiceError::UploadStateConflict);
        }
        let file = self.upload_file_row(&session, user).await?;
        if file.state != "uploading" {
            return Err(ServiceError::UploadStateConflict);
        }
        let purpose = UploadPurpose::parse(&session.purpose).ok_or(ServiceError::Internal)?;
        let declared_size =
            u64::try_from(session.declared_size).map_err(|_| ServiceError::Internal)?;
        let part_size = u64::try_from(session.part_size.ok_or(ServiceError::Internal)?)
            .map_err(|_| ServiceError::Internal)?;
        let part_count = i64::from(session.part_count.ok_or(ServiceError::Internal)?);
        if request.parts.is_empty() || request.parts.len() > MAX_PART_NUMBERS {
            return Err(ServiceError::InvalidRequest);
        }
        let mut submitted: BTreeMap<i64, String> = BTreeMap::new();
        for part in &request.parts {
            if part.part_number < 1 || part.part_number > part_count {
                return Err(ServiceError::UploadPartConflict);
            }
            if part.etag.is_empty() || part.etag.len() > 256 {
                return Err(ServiceError::InvalidRequest);
            }
            if submitted
                .insert(part.part_number, normalize_etag(&part.etag))
                .is_some()
            {
                return Err(ServiceError::UploadPartConflict);
            }
        }
        if submitted.len() != part_count as usize
            || (1..=part_count).any(|number| !submitted.contains_key(&number))
        {
            return Err(ServiceError::UploadIncomplete);
        }
        let storage_upload_id = session
            .storage_upload_id
            .as_deref()
            .ok_or(ServiceError::Internal)?;
        let key = objects::staging_key(session.file_id);
        let listed = match self.s3.list_parts(&key, storage_upload_id).await {
            Ok(parts) => Some(parts),
            Err(S3Error::NoSuchUpload) => None,
            Err(_) => {
                tracing::warn!(
                    code = "files_upload_list_parts_failed",
                    upload_id = %session.upload_id
                );
                return Err(ServiceError::DependencyUnavailable);
            }
        };
        if let Some(parts) = listed {
            let mut actual: BTreeMap<i64, crate::s3::UploadedPart> = BTreeMap::new();
            for part in parts {
                if part.part_number < 1 || part.part_number > part_count {
                    return Err(ServiceError::UploadPartConflict);
                }
                if actual.insert(part.part_number, part).is_some() {
                    return Err(ServiceError::UploadPartConflict);
                }
            }
            if actual.len() != part_count as usize {
                return Err(ServiceError::UploadIncomplete);
            }
            let mut complete_parts = Vec::with_capacity(part_count as usize);
            for number in 1..=part_count {
                let Some(part) = actual.get(&number) else {
                    return Err(ServiceError::UploadIncomplete);
                };
                let Some(etag) = submitted.get(&number) else {
                    return Err(ServiceError::UploadIncomplete);
                };
                let expected = expected_part_size(number, part_count, part_size, declared_size);
                if part.size != expected {
                    return Err(ServiceError::UploadPartConflict);
                }
                if normalize_etag(&part.etag) != *etag {
                    return Err(ServiceError::UploadPartConflict);
                }
                complete_parts.push(crate::s3::CompletePart {
                    part_number: number,
                    etag: part.etag.clone(),
                });
            }
            if self
                .s3
                .complete_multipart(&key, storage_upload_id, &complete_parts)
                .await
                .is_err()
            {
                tracing::warn!(
                    code = "files_upload_complete_failed",
                    upload_id = %session.upload_id
                );
                return Err(ServiceError::DependencyUnavailable);
            }
            let size = match objects::object_size(
                self.store.as_ref(),
                &objects::staging_path(session.file_id),
            )
            .await
            {
                Ok(size) => size,
                Err(_) => return Err(ServiceError::DependencyUnavailable),
            };
            if size != Some(declared_size) {
                self.reject_upload(&session).await;
                return Err(if size.is_none() {
                    ServiceError::UploadIncomplete
                } else {
                    ServiceError::UploadPartConflict
                });
            }
        } else {
            let size = match objects::object_size(
                self.store.as_ref(),
                &objects::staging_path(session.file_id),
            )
            .await
            {
                Ok(size) => size,
                Err(_) => return Err(ServiceError::DependencyUnavailable),
            };
            match size {
                Some(size) if size == declared_size => {}
                Some(_) => {
                    self.reject_upload(&session).await;
                    return Err(ServiceError::UploadPartConflict);
                }
                None => return Err(ServiceError::UploadStateConflict),
            }
        }
        self.finalize_object_upload(&session, &file, purpose).await
    }

    pub async fn object_form_complete(
        &self,
        user: &AuthenticatedUser,
        request: FormCompleteRequest,
    ) -> Result<FileView, ServiceError> {
        let session = self.load_owned_upload(user, request.upload_id).await?;
        if session.mode != "form" {
            return Err(ServiceError::UploadStateConflict);
        }
        if session.state == "completed" {
            return self.completed_upload_view(&session, user).await;
        }
        let now = Utc::now();
        let state = effective_upload_state(&session.state, session.expires_at, now);
        if state == "expired" {
            return Err(ServiceError::UploadExpired);
        }
        if state != "open" {
            return Err(ServiceError::UploadStateConflict);
        }
        let file = self.upload_file_row(&session, user).await?;
        if file.state != "uploading" {
            return Err(ServiceError::UploadStateConflict);
        }
        let purpose = UploadPurpose::parse(&session.purpose).ok_or(ServiceError::Internal)?;
        self.finalize_object_upload(&session, &file, purpose).await
    }

    pub async fn object_upload_state(
        &self,
        user: &AuthenticatedUser,
        upload_id: SnowflakeId,
    ) -> Result<UploadStateView, ServiceError> {
        let session = self.load_owned_upload(user, upload_id).await?;
        Ok(upload_state_view(&session))
    }

    pub async fn object_abort_upload(
        &self,
        user: &AuthenticatedUser,
        upload_id: SnowflakeId,
    ) -> Result<(), ServiceError> {
        let session = self.load_owned_upload(user, upload_id).await?;
        let now = Utc::now();
        let state = effective_upload_state(&session.state, session.expires_at, now);
        match state {
            "completed" | "failed" => return Err(ServiceError::UploadStateConflict),
            "aborted" => return Ok(()),
            _ => {}
        }
        let key = objects::staging_key(session.file_id);
        if session.mode == "multipart" {
            if let Some(storage_upload_id) = session.storage_upload_id.as_deref() {
                match self.s3.abort_multipart(&key, storage_upload_id).await {
                    Ok(()) | Err(S3Error::NoSuchUpload) => {}
                    Err(_) => return Err(ServiceError::DependencyUnavailable),
                }
            }
            if objects::delete_object(self.store.as_ref(), &objects::staging_path(session.file_id))
                .await
                .is_err()
            {
                tracing::warn!(
                    code = "files_upload_abort_staging_delete_failed",
                    upload_id = %upload_id
                );
            }
        } else if objects::delete_object(
            self.store.as_ref(),
            &objects::staging_path(session.file_id),
        )
        .await
        .is_err()
        {
            return Err(ServiceError::DependencyUnavailable);
        }
        if state == "expired" {
            store::mark_file_deleting(&self.pool, session.file_id)
                .await
                .map_err(db_error)?;
            return Ok(());
        }
        let changed = store::finish_upload_session(
            &self.pool,
            session.upload_id,
            session.file_id,
            UploadFinishState::Aborted,
        )
        .await
        .map_err(db_error)?;
        if changed {
            return Ok(());
        }
        let latest = store::get_upload_session(&self.pool, upload_id)
            .await
            .map_err(db_error)?
            .ok_or(ServiceError::UploadNotFound)?;
        if latest.state == "aborted" {
            Ok(())
        } else {
            Err(ServiceError::UploadStateConflict)
        }
    }

    pub async fn object_access_url(
        &self,
        user: &AuthenticatedUser,
        request: AccessUrlRequest,
        grant: Option<&str>,
    ) -> Result<AccessUrlView, ServiceError> {
        let variant = match request.variant.as_deref().unwrap_or("original") {
            "original" => "original",
            "thumbnail" => "thumbnail",
            _ => return Err(ServiceError::InvalidRequest),
        };
        let row = self.read_file(user, request.file_id, grant).await?;
        let key = if variant == "thumbnail" {
            if !row.has_thumbnail || !row.is_safe_bitmap() {
                return Err(ServiceError::FileNotFound);
            }
            objects::thumbnail_key(row.id)
        } else {
            objects::original_key(row.id)
        };
        let now = Utc::now();
        let ttl = ACCESS_URL_MAX_TTL_SECONDS as u64;
        let url = self
            .s3
            .presigned_get(&key, now, ttl)
            .map_err(|_| ServiceError::Internal)?;
        Ok(AccessUrlView {
            file_id: row.id,
            variant: variant.to_string(),
            url: url.to_string(),
            expires_at: now + ChronoDuration::seconds(ACCESS_URL_MAX_TTL_SECONDS),
        })
    }

    async fn finalize_object_upload(
        &self,
        session: &UploadSessionRow,
        file: &FileRow,
        purpose: UploadPurpose,
    ) -> Result<FileView, ServiceError> {
        let file_id = session.file_id;
        let declared_size = session.declared_size;
        let staging = objects::staging_path(file_id);
        let staging_size = objects::object_size(self.store.as_ref(), &staging)
            .await
            .map_err(|_| ServiceError::DependencyUnavailable)?;
        let Some(staging_size) = staging_size else {
            return self
                .completed_view_if_any(session)
                .await?
                .ok_or(ServiceError::UploadIncomplete);
        };
        if staging_size != declared_size as u64 {
            return Err(ServiceError::UploadPartConflict);
        }
        let (temp, total) = match self
            .download_upload_to_temp(&staging, declared_size as u64)
            .await
        {
            Ok(value) => value,
            Err(ServiceError::UploadIncomplete) => {
                return self
                    .completed_view_if_any(session)
                    .await?
                    .ok_or(ServiceError::UploadIncomplete);
            }
            Err(error) => return Err(error),
        };
        if total != declared_size as u64 {
            return Err(ServiceError::UploadPartConflict);
        }
        let inspected = match self
            .inspect_staged_file(temp.path(), purpose, &file.name)
            .await
        {
            Ok(inspected) => inspected,
            Err(error) => {
                if matches!(
                    error,
                    ServiceError::ImageInvalid
                        | ServiceError::ImageLimitExceeded
                        | ServiceError::UnsupportedMediaType
                ) {
                    self.reject_upload(session).await;
                }
                return Err(error);
            }
        };
        let mut total = total;
        if inspected.moment_reencode {
            let reencode_path = temp.path().to_path_buf();
            let reencoded =
                tokio::task::spawn_blocking(move || images::reencode_to_png(&reencode_path)).await;
            let bytes = match reencoded {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(_)) => {
                    self.reject_upload(session).await;
                    return Err(ServiceError::ImageInvalid);
                }
                Err(_) => {
                    self.reject_upload(session).await;
                    return Err(ServiceError::Internal);
                }
            };
            if objects::put_bytes(self.store.as_ref(), &staging, bytes.clone())
                .await
                .is_err()
            {
                tracing::warn!(
                    code = "files_moment_reencode_store_failed",
                    file_id = %file_id
                );
                return Err(ServiceError::DependencyUnavailable);
            }
            total = bytes.len() as u64;
        }
        let has_thumbnail = self.store_thumbnail(file_id, inspected.thumbnail).await;
        if objects::copy_object(
            self.store.as_ref(),
            &staging,
            &objects::original_path(file_id),
        )
        .await
        .is_err()
        {
            tracing::warn!(
                code = "files_upload_finalize_copy_failed",
                file_id = %file_id
            );
            return Err(ServiceError::DependencyUnavailable);
        }
        let outcome = store::complete_upload_session(
            &self.pool,
            session.upload_id,
            file_id,
            &store::UploadCompletion {
                content_type: &inspected.content_type,
                size: total as i64,
                width: inspected.width,
                height: inspected.height,
                duration_ms: inspected.duration_ms,
                has_thumbnail,
            },
        )
        .await
        .map_err(db_error)?;
        match outcome {
            store::UploadCompletionOutcome::Completed => {
                if objects::delete_object(self.store.as_ref(), &staging)
                    .await
                    .is_err()
                {
                    tracing::warn!(code = "files_staging_cleanup_failed", file_id = %file_id);
                }
                Ok(FileView {
                    id: file_id,
                    name: file.name.clone(),
                    content_type: inspected.content_type,
                    size: total as i64,
                    width: inspected.width,
                    height: inspected.height,
                    duration_ms: inspected.duration_ms,
                    has_thumbnail,
                })
            }
            store::UploadCompletionOutcome::AlreadyCompleted => {
                let _ = objects::delete_object(self.store.as_ref(), &staging).await;
                let file = store::get_file(&self.pool, file_id)
                    .await
                    .map_err(db_error)?
                    .ok_or(ServiceError::UploadStateConflict)?;
                if file.state != "ready" {
                    return Err(ServiceError::UploadStateConflict);
                }
                Ok(file.view())
            }
            store::UploadCompletionOutcome::Expired => Err(ServiceError::UploadExpired),
            store::UploadCompletionOutcome::StateConflict => Err(ServiceError::UploadStateConflict),
            store::UploadCompletionOutcome::Missing => Err(ServiceError::UploadNotFound),
        }
    }

    async fn completed_view_if_any(
        &self,
        session: &UploadSessionRow,
    ) -> Result<Option<FileView>, ServiceError> {
        let Some(latest) = store::get_upload_session(&self.pool, session.upload_id)
            .await
            .map_err(db_error)?
        else {
            return Ok(None);
        };
        if latest.state != "completed" {
            return Ok(None);
        }
        let Some(file) = store::get_file(&self.pool, latest.file_id)
            .await
            .map_err(db_error)?
        else {
            return Ok(None);
        };
        if file.state != "ready" {
            return Ok(None);
        }
        Ok(Some(file.view()))
    }

    async fn reject_upload(&self, session: &UploadSessionRow) {
        if objects::delete_object(self.store.as_ref(), &objects::staging_path(session.file_id))
            .await
            .is_err()
        {
            tracing::warn!(
                code = "files_upload_reject_cleanup_failed",
                upload_id = %session.upload_id
            );
        }
        if store::finish_upload_session(
            &self.pool,
            session.upload_id,
            session.file_id,
            UploadFinishState::Failed,
        )
        .await
        .is_err()
        {
            tracing::warn!(
                code = "files_upload_reject_state_failed",
                upload_id = %session.upload_id
            );
        }
    }

    async fn download_upload_to_temp(
        &self,
        path: &object_store::path::Path,
        max_bytes: u64,
    ) -> Result<(tempfile::NamedTempFile, u64), ServiceError> {
        let result = self.store.get(path).await.map_err(|error| {
            if objects::is_not_found(&error) {
                ServiceError::UploadIncomplete
            } else {
                ServiceError::DependencyUnavailable
            }
        })?;
        let mut temp = tempfile::NamedTempFile::new().map_err(|_| ServiceError::Internal)?;
        let mut stream = result.into_stream();
        let mut total = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| {
                if objects::is_not_found(&error) {
                    ServiceError::UploadIncomplete
                } else {
                    ServiceError::DependencyUnavailable
                }
            })?;
            total = total.saturating_add(chunk.len() as u64);
            if total > max_bytes {
                return Err(ServiceError::UploadPartConflict);
            }
            if std::io::Write::write_all(temp.as_file_mut(), &chunk).is_err() {
                return Err(ServiceError::Internal);
            }
        }
        if std::io::Write::flush(temp.as_file_mut()).is_err() {
            return Err(ServiceError::Internal);
        }
        Ok((temp, total))
    }

    async fn inspect_staged_file(
        &self,
        path: &std::path::Path,
        purpose: UploadPurpose,
        display_name: &str,
    ) -> Result<StagedInspection, ServiceError> {
        let inspect_path = path.to_path_buf();
        let inspect_name = display_name.to_string();
        let permit = self
            .decode_semaphore
            .acquire()
            .await
            .map_err(|_| ServiceError::Internal)?;
        let inspection =
            tokio::task::spawn_blocking(move || images::inspect(&inspect_path, &inspect_name))
                .await;
        drop(permit);
        let inspection = match inspection {
            Ok(Ok(inspection)) => inspection,
            Ok(Err(images::InspectError::LimitExceeded)) => {
                return Err(ServiceError::ImageLimitExceeded);
            }
            Ok(Err(images::InspectError::Invalid)) => return Err(ServiceError::ImageInvalid),
            Err(_) => return Err(ServiceError::Internal),
        };
        match inspection {
            Inspection::SafeImage(image) => {
                let moment_reencode = purpose == UploadPurpose::Moment;
                Ok(StagedInspection {
                    content_type: if moment_reencode {
                        "image/png".to_string()
                    } else {
                        image.info.content_type.to_string()
                    },
                    width: Some(image.info.width as i32),
                    height: Some(image.info.height as i32),
                    duration_ms: None,
                    thumbnail: image.thumbnail,
                    moment_reencode,
                })
            }
            Inspection::Opaque => {
                if purpose == UploadPurpose::Moment {
                    if let Some(video) = media::sniff_video(path) {
                        Ok(StagedInspection {
                            content_type: video.to_string(),
                            width: None,
                            height: None,
                            duration_ms: None,
                            thumbnail: None,
                            moment_reencode: false,
                        })
                    } else {
                        Err(ServiceError::UnsupportedMediaType)
                    }
                } else if purpose == UploadPurpose::Message {
                    if let Some(media) = media::probe_message_media(path) {
                        Ok(StagedInspection {
                            content_type: media.content_type.to_string(),
                            width: None,
                            height: None,
                            duration_ms: media.duration_ms,
                            thumbnail: None,
                            moment_reencode: false,
                        })
                    } else {
                        Ok(StagedInspection {
                            content_type: "application/octet-stream".to_string(),
                            width: None,
                            height: None,
                            duration_ms: None,
                            thumbnail: None,
                            moment_reencode: false,
                        })
                    }
                } else {
                    Err(ServiceError::UnsupportedMediaType)
                }
            }
            Inspection::ActiveContent => Err(ServiceError::UnsupportedMediaType),
        }
    }

    async fn store_thumbnail(&self, file_id: SnowflakeId, thumbnail: Option<Vec<u8>>) -> bool {
        let Some(bytes) = thumbnail else {
            return false;
        };
        let path = objects::thumbnail_path(file_id);
        match objects::put_bytes(self.store.as_ref(), &path, bytes).await {
            Ok(()) => true,
            Err(_) => {
                tracing::warn!(code = "files_thumbnail_upload_failed", file_id = %file_id);
                let _ = objects::delete_object(self.store.as_ref(), &path).await;
                false
            }
        }
    }

    fn reserve_caller(&self, token: &str) -> Option<ReserveCaller> {
        if bool::from(
            token
                .as_bytes()
                .ct_eq(self.collaboration_service_token.as_bytes()),
        ) {
            Some(ReserveCaller::Collaboration)
        } else if bool::from(token.as_bytes().ct_eq(self.social_service_token.as_bytes())) {
            Some(ReserveCaller::Social)
        } else {
            None
        }
    }

    pub async fn reserve(
        &self,
        token: &str,
        request: ReserveRequest,
    ) -> Result<Vec<ReservedReference>, ServiceError> {
        let caller = self
            .reserve_caller(token)
            .ok_or(ServiceError::Unauthorized)?;
        validate_reserve_shape(&request)?;
        if !caller_may_reserve(caller, &request.ref_type) {
            return Err(ServiceError::InvalidRequest);
        }
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        // Lock files in ascending id order to avoid cross-request deadlocks.
        let mut file_ids: Vec<SnowflakeId> =
            request.items.iter().map(|item| item.file_id).collect();
        file_ids.sort();
        let mut locked: HashMap<SnowflakeId, FileRow> = HashMap::new();
        for file_id in file_ids {
            let row = store::lock_file(&mut tx, file_id)
                .await
                .map_err(db_error)?
                .ok_or(ServiceError::FileNotFound)?;
            locked.insert(file_id, row);
        }
        // Reference rows are locked in ascending file-id order too, matching
        // the worker's event path. Responses stay in request order.
        let mut order: Vec<usize> = (0..request.items.len()).collect();
        order.sort_by_key(|&index| request.items[index].file_id);
        let mut results: Vec<Option<ReservedReference>> =
            (0..request.items.len()).map(|_| None).collect();
        for index in order {
            let item = &request.items[index];
            let row = locked.get(&item.file_id).ok_or(ServiceError::Internal)?;
            let catalog_publication = if matches!(item.use_kind.as_str(), "sticker" | "favorite") {
                crate::sticker_catalog::publication_for_reserve(&mut tx, item.file_id)
                    .await.map_err(db_error)?
            } else {
                None
            };
            validate_file_for_reserve(&request, item, row, catalog_publication)?;
            let existing =
                store::lock_reference(&mut tx, item.file_id, &request.ref_type, request.ref_id)
                    .await
                    .map_err(db_error)?;
            let result = if let Some(existing) = existing {
                if existing.scope_id != request.scope_id {
                    if existing.ref_version == request.ref_version {
                        return Err(ServiceError::ReferenceConflict);
                    }
                    if existing.ref_version < request.ref_version {
                        // A stale reference for a different scope is replaced by
                        // the higher version reservation of the same business ref.
                        store::reset_reference_reservation(
                            &mut tx,
                            item.file_id,
                            &request.ref_type,
                            request.ref_id,
                            request.scope_id,
                            request.ref_version,
                        )
                        .await
                        .map_err(db_error)?;
                        ReservedReference {
                            file_id: item.file_id,
                            ref_type: request.ref_type.clone(),
                            ref_id: request.ref_id,
                            scope_id: request.scope_id,
                            ref_version: request.ref_version,
                            confirmed: false,
                        }
                    } else {
                        return Err(ServiceError::ReferenceVersionConflict);
                    }
                } else if existing.ref_version == request.ref_version {
                    ReservedReference {
                        file_id: item.file_id,
                        ref_type: request.ref_type.clone(),
                        ref_id: request.ref_id,
                        scope_id: existing.scope_id,
                        ref_version: existing.ref_version,
                        confirmed: existing.confirmed_at.is_some(),
                    }
                } else if existing.ref_version < request.ref_version {
                    store::reset_reference_reservation(
                        &mut tx,
                        item.file_id,
                        &request.ref_type,
                        request.ref_id,
                        request.scope_id,
                        request.ref_version,
                    )
                    .await
                    .map_err(db_error)?;
                    ReservedReference {
                        file_id: item.file_id,
                        ref_type: request.ref_type.clone(),
                        ref_id: request.ref_id,
                        scope_id: request.scope_id,
                        ref_version: request.ref_version,
                        confirmed: false,
                    }
                } else {
                    return Err(ServiceError::ReferenceVersionConflict);
                }
            } else {
                store::insert_reference(
                    &mut tx,
                    item.file_id,
                    &request.ref_type,
                    request.ref_id,
                    request.scope_id,
                    request.ref_version,
                )
                .await
                .map_err(db_error)?;
                ReservedReference {
                    file_id: item.file_id,
                    ref_type: request.ref_type.clone(),
                    ref_id: request.ref_id,
                    scope_id: request.scope_id,
                    ref_version: request.ref_version,
                    confirmed: false,
                }
            };
            results[index] = Some(result);
        }
        tx.commit().await.map_err(db_error)?;
        results
            .into_iter()
            .map(|result| result.ok_or(ServiceError::Internal))
            .collect::<Result<Vec<_>, _>>()
    }
}

fn normalize_initiate_request(
    mode: &str,
    request: ObjectInitiateRequest,
) -> Result<NormalizedInitiate, ServiceError> {
    let purpose = UploadPurpose::parse(&request.purpose).ok_or(ServiceError::InvalidPurpose)?;
    if request.name.trim().is_empty() || request.name.chars().count() > 200 {
        return Err(ServiceError::InvalidFilename);
    }
    let name = sanitize_filename(&request.name);
    if request.size == 0 {
        return Err(ServiceError::FileEmpty);
    }
    if request.size > purpose.max_bytes() {
        return Err(ServiceError::PayloadTooLarge);
    }
    if let Some(content_type) = &request.content_type {
        if content_type.trim().is_empty()
            || content_type.len() > MAX_CONTENT_TYPE_BYTES
            || !content_type
                .bytes()
                .all(|byte| (0x20..=0x7e).contains(&byte))
        {
            return Err(ServiceError::InvalidRequest);
        }
    }
    if !valid_idempotency_key(&request.idempotency_key) {
        return Err(ServiceError::InvalidRequest);
    }
    let (part_size, part_count) = if mode == "multipart" {
        let (part_size, part_count) = purpose.part_plan(request.size)?;
        (Some(part_size), Some(part_count))
    } else {
        (None, None)
    };
    let request_fingerprint = upload_request_fingerprint(
        mode,
        purpose.as_str(),
        &name,
        request.size,
        request.content_type.as_deref(),
    );
    Ok(NormalizedInitiate {
        purpose,
        name,
        size: request.size,
        idempotency_key: request.idempotency_key,
        request_fingerprint,
        part_size,
        part_count,
    })
}

fn valid_idempotency_key(key: &str) -> bool {
    (1..=MAX_IDEMPOTENCY_KEY_BYTES).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

fn upload_request_fingerprint(
    mode: &str,
    purpose: &str,
    name: &str,
    size: u64,
    content_type: Option<&str>,
) -> String {
    let size_text = size.to_string();
    let fields: [&[u8]; 5] = [
        mode.as_bytes(),
        purpose.as_bytes(),
        name.as_bytes(),
        size_text.as_bytes(),
        content_type.unwrap_or("").as_bytes(),
    ];
    let mut hasher = Sha256::new();
    hasher.update(b"syncwave-files-upload-request-v1");
    for field in fields {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field);
    }
    hex::encode(hasher.finalize())
}

fn effective_upload_state(state: &str, expires_at: DateTime<Utc>, now: DateTime<Utc>) -> &str {
    if state == "open" && expires_at <= now {
        "expired"
    } else {
        state
    }
}

fn upload_state_view(row: &UploadSessionRow) -> UploadStateView {
    let now = Utc::now();
    UploadStateView {
        upload_id: row.upload_id,
        file_id: row.file_id,
        purpose: row.purpose.clone(),
        mode: row.mode.clone(),
        state: effective_upload_state(&row.state, row.expires_at, now).to_string(),
        part_size: row.part_size.and_then(|value| u64::try_from(value).ok()),
        part_count: row.part_count.and_then(|value| u32::try_from(value).ok()),
        expires_at: row.expires_at,
    }
}

fn multipart_initiate_view(row: &UploadSessionRow) -> Result<MultipartInitiateView, ServiceError> {
    let purpose = UploadPurpose::parse(&row.purpose).ok_or(ServiceError::Internal)?;
    let part_size = row
        .part_size
        .and_then(|value| u64::try_from(value).ok())
        .ok_or(ServiceError::Internal)?;
    let part_count = row
        .part_count
        .and_then(|value| u32::try_from(value).ok())
        .ok_or(ServiceError::Internal)?;
    Ok(MultipartInitiateView {
        upload_id: row.upload_id,
        file_id: row.file_id,
        purpose: row.purpose.clone(),
        mode: row.mode.clone(),
        state: effective_upload_state(&row.state, row.expires_at, Utc::now()).to_string(),
        part_size,
        part_count,
        expires_at: row.expires_at,
        max_file_bytes: purpose.max_bytes(),
    })
}

fn multipart_existing_view(
    row: &UploadSessionRow,
    fingerprint: &str,
) -> Result<MultipartInitiateView, ServiceError> {
    if row.request_fingerprint != fingerprint || row.mode != "multipart" {
        return Err(ServiceError::UploadIdempotencyConflict);
    }
    if effective_upload_state(&row.state, row.expires_at, Utc::now()) == "expired" {
        return Err(ServiceError::UploadExpired);
    }
    multipart_initiate_view(row)
}

fn normalize_etag(etag: &str) -> String {
    let trimmed = etag.trim();
    let trimmed = trimmed.strip_prefix("W/").unwrap_or(trimmed);
    trimmed.trim_matches('"').to_string()
}

fn expected_part_size(number: i64, part_count: i64, part_size: u64, declared_size: u64) -> u64 {
    if number == part_count {
        declared_size - part_size * (part_count as u64 - 1)
    } else {
        part_size
    }
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(database) => database.code().as_deref() == Some("23505"),
        _ => false,
    }
}

pub(crate) fn sanitize_filename(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for character in raw.chars() {
        if character.is_control()
            || character == '/'
            || character == '\\'
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            cleaned.push('_');
        } else {
            cleaned.push(character);
        }
    }
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        return "file".to_string();
    }
    let truncated: String = trimmed.chars().take(200).collect();
    if truncated.is_empty() {
        "file".to_string()
    } else {
        truncated
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReserveCaller {
    Collaboration,
    Social,
}

fn caller_may_reserve(caller: ReserveCaller, ref_type: &str) -> bool {
    match caller {
        ReserveCaller::Collaboration => {
            matches!(ref_type, "message" | "room_avatar" | "sticker_favorite")
        }
        ReserveCaller::Social => matches!(ref_type, "moment" | "moment_cover"),
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReserveRequest {
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    #[serde(default)]
    pub scope_id: Option<SnowflakeId>,
    pub ref_version: i64,
    pub actor_user_id: SnowflakeId,
    pub items: Vec<ReserveItem>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReserveItem {
    pub file_id: SnowflakeId,
    #[serde(rename = "use")]
    pub use_kind: String,
    pub use_basis: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReservedReference {
    pub file_id: SnowflakeId,
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    pub scope_id: Option<SnowflakeId>,
    pub ref_version: i64,
    pub confirmed: bool,
}

pub fn validate_reserve_shape(request: &ReserveRequest) -> Result<(), ServiceError> {
    if request.ref_version <= 0
        || request.items.is_empty()
        || request.items.len() > MAX_RESERVE_ITEMS
    {
        return Err(ServiceError::InvalidRequest);
    }
    match request.ref_type.as_str() {
        "message" => {
            if request.scope_id.is_none() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        "room_avatar" => {
            if request.items.len() != 1 {
                return Err(ServiceError::InvalidRequest);
            }
            if request.scope_id.is_none() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        "sticker_favorite" => {
            if request.items.len() != 1 || request.scope_id.is_some() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        "moment" => {
            if request.scope_id.is_some() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        "moment_cover" => {
            if request.items.len() != 1 || request.scope_id.is_some() {
                return Err(ServiceError::InvalidRequest);
            }
        }
        _ => return Err(ServiceError::InvalidRequest),
    }
    let mut seen = BTreeSet::new();
    for item in &request.items {
        if !seen.insert(item.file_id) {
            return Err(ServiceError::InvalidRequest);
        }
        let valid_use = match request.ref_type.as_str() {
            "message" => matches!(
                item.use_kind.as_str(),
                "image" | "voice" | "video" | "file" | "sticker"
            ),
            "room_avatar" => item.use_kind == "room_avatar",
            "sticker_favorite" => item.use_kind == "favorite",
            "moment" => matches!(item.use_kind.as_str(), "image" | "video"),
            "moment_cover" => item.use_kind == "moment_cover",
            _ => false,
        };
        if !valid_use {
            return Err(ServiceError::InvalidRequest);
        }
        let valid_basis = match request.ref_type.as_str() {
            "message" => match item.use_kind.as_str() {
                "sticker" => matches!(item.use_basis.as_str(), "owner" | "favorite"),
                _ => item.use_basis == "owner",
            },
            "room_avatar" => item.use_basis == "owner",
            "sticker_favorite" => matches!(item.use_basis.as_str(), "owner" | "source_visible"),
            "moment" | "moment_cover" => item.use_basis == "owner",
            _ => false,
        };
        if !valid_basis {
            return Err(ServiceError::InvalidRequest);
        }
    }
    Ok(())
}

fn validate_file_for_reserve(
    request: &ReserveRequest,
    item: &ReserveItem,
    row: &FileRow,
    catalog_publication: Option<bool>,
) -> Result<(), ServiceError> {
    if row.state != "ready" {
        return Err(ServiceError::FileUnavailable);
    }
    if let Some(published) = catalog_publication {
        let from_history = item.use_kind == "favorite" && item.use_basis == "source_visible";
        return if (published || from_history) && row.purpose == "sticker" && row.is_safe_bitmap() {
            Ok(())
        } else {
            Err(ServiceError::ReferenceForbidden)
        };
    }
    // Trusted Collaboration assertions (`favorite` for a sticker message,
    // `source_visible` for a favorite) are not upload-owner claims: Files only
    // proves its own facts (ready + safe bitmap) and never calls Collaboration
    // back. Owner-basis references keep the strict owner/purpose checks.
    let (expected_purpose, safe_bitmap, owner_required) =
        match (request.ref_type.as_str(), item.use_kind.as_str()) {
            ("message", "image") => (Some("message"), true, true),
            ("message", "voice") => (Some("message"), false, true),
            ("message", "video") => (Some("message"), false, true),
            ("message", "file") => (Some("message"), false, true),
            ("message", "sticker") => match item.use_basis.as_str() {
                "owner" => (Some("sticker"), true, true),
                "favorite" => (None, true, false),
                _ => return Err(ServiceError::ReferenceForbidden),
            },
            ("room_avatar", "room_avatar") => (Some("room_avatar"), true, true),
            ("sticker_favorite", "favorite") => match item.use_basis.as_str() {
                "owner" => (Some("sticker"), true, true),
                "source_visible" => (None, true, false),
                _ => return Err(ServiceError::ReferenceForbidden),
            },
            ("moment", "image") => (Some("moment"), true, true),
            ("moment", "video") => (Some("moment"), false, true),
            ("moment_cover", "moment_cover") => (Some("moment"), true, true),
            _ => return Err(ServiceError::ReferenceForbidden),
        };
    if expected_purpose.is_some_and(|purpose| row.purpose != purpose) {
        return Err(ServiceError::ReferenceForbidden);
    }
    if owner_required && row.owner_id != request.actor_user_id {
        return Err(ServiceError::ReferenceForbidden);
    }
    if safe_bitmap && !row.is_safe_bitmap() {
        return Err(ServiceError::ReferenceForbidden);
    }
    if request.ref_type == "moment"
        && item.use_kind == "video"
        && !matches!(
            row.content_type.as_deref(),
            Some("video/mp4" | "video/webm")
        )
    {
        return Err(ServiceError::ReferenceForbidden);
    }
    if request.ref_type == "message" {
        match item.use_kind.as_str() {
            "voice"
                if !matches!(
                    row.content_type.as_deref(),
                    Some(
                        "audio/wav"
                            | "audio/mpeg"
                            | "audio/ogg"
                            | "audio/mp4"
                            | "audio/amr"
                            | "audio/amr-wb"
                            | "audio/flac"
                    )
                ) || row.duration_ms.is_none() =>
            {
                return Err(ServiceError::ReferenceForbidden);
            }
            "video"
                if !matches!(
                    row.content_type.as_deref(),
                    Some("video/mp4" | "video/webm")
                ) || row.duration_ms.is_none() =>
            {
                return Err(ServiceError::ReferenceForbidden);
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn identity_error(error: IdentityCallError) -> ServiceError {
    match error {
        IdentityCallError::Unauthorized => ServiceError::Unauthorized,
        IdentityCallError::Unavailable => ServiceError::DependencyUnavailable,
    }
}

pub fn db_error(error: sqlx::Error) -> ServiceError {
    use sqlx::Error;
    match &error {
        Error::PoolTimedOut
        | Error::PoolClosed
        | Error::Io(_)
        | Error::Tls(_)
        | Error::Protocol(_)
        | Error::WorkerCrashed => {
            tracing::error!(code = "files_store_unavailable");
            ServiceError::DependencyUnavailable
        }
        _ => {
            tracing::error!(code = "files_store_error");
            ServiceError::Internal
        }
    }
}

fn upload_failure_code(error: ServiceError) -> &'static str {
    match error {
        ServiceError::PayloadTooLarge => "payload_too_large",
        ServiceError::DependencyUnavailable => "dependency_unavailable",
        ServiceError::InvalidRequest => "length_mismatch",
        _ => "upload_failed",
    }
}

pub fn object_error(error: object_store::Error) -> ServiceError {
    tracing::error!(code = "files_object_storage_error");
    if objects::is_not_found(&error) {
        ServiceError::Internal
    } else {
        ServiceError::DependencyUnavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: i64) -> SnowflakeId {
        SnowflakeId::from_raw(value).expect("positive id")
    }

    fn reserve(ref_type: &str, use_kind: &str) -> ReserveRequest {
        ReserveRequest {
            ref_type: ref_type.to_string(),
            ref_id: id(100),
            scope_id: None,
            ref_version: 1,
            actor_user_id: id(200),
            items: vec![ReserveItem {
                file_id: id(300),
                use_kind: use_kind.to_string(),
                use_basis: "owner".to_string(),
            }],
        }
    }

    #[test]
    fn moment_purpose_and_moment_reserve_shapes_are_current_contract_only() {
        assert_eq!(UploadPurpose::parse("moment"), Some(UploadPurpose::Moment));
        assert_eq!(UploadPurpose::Moment.max_bytes(), 25 * 1024 * 1024);
        assert_eq!(UploadPurpose::Moment.as_str(), "moment");

        assert!(validate_reserve_shape(&reserve("moment", "image")).is_ok());
        assert!(validate_reserve_shape(&reserve("moment", "video")).is_ok());
        assert!(validate_reserve_shape(&reserve("moment_cover", "moment_cover")).is_ok());
        assert!(validate_reserve_shape(&reserve("moment", "file")).is_err());
        let mut with_scope = reserve("moment", "image");
        with_scope.scope_id = Some(id(400));
        assert!(validate_reserve_shape(&with_scope).is_err());
        let mut two_covers = reserve("moment_cover", "moment_cover");
        two_covers.items.push(ReserveItem {
            file_id: id(301),
            use_kind: "moment_cover".to_string(),
            use_basis: "owner".to_string(),
        });
        assert!(validate_reserve_shape(&two_covers).is_err());
    }

    #[test]
    fn message_attachment_reserve_shapes_include_voice_and_video() {
        for kind in ["image", "voice", "video", "file", "sticker"] {
            let mut request = reserve("message", kind);
            request.scope_id = Some(id(400));
            assert!(
                validate_reserve_shape(&request).is_ok(),
                "message use kind {kind}"
            );
        }
        for kind in ["voice", "video", "file"] {
            let mut request = reserve("message", kind);
            request.scope_id = Some(id(400));
            request.items[0].use_basis = "favorite".to_string();
            assert!(validate_reserve_shape(&request).is_err());
        }
        let mut without_scope = reserve("message", "voice");
        without_scope.scope_id = None;
        assert!(validate_reserve_shape(&without_scope).is_err());
        let mut unknown = reserve("message", "audio");
        unknown.scope_id = Some(id(400));
        assert!(validate_reserve_shape(&unknown).is_err());
    }

    #[test]
    fn reserve_callers_cannot_cross_ref_type_families() {
        assert!(caller_may_reserve(ReserveCaller::Social, "moment"));
        assert!(caller_may_reserve(ReserveCaller::Social, "moment_cover"));
        assert!(!caller_may_reserve(ReserveCaller::Social, "message"));
        assert!(!caller_may_reserve(
            ReserveCaller::Social,
            "sticker_favorite"
        ));
        assert!(caller_may_reserve(ReserveCaller::Collaboration, "message"));
        assert!(caller_may_reserve(
            ReserveCaller::Collaboration,
            "sticker_favorite"
        ));
        assert!(!caller_may_reserve(ReserveCaller::Collaboration, "moment"));
        assert!(!caller_may_reserve(
            ReserveCaller::Collaboration,
            "moment_cover"
        ));
    }

    #[test]
    fn multipart_part_plans_use_the_frozen_minimum_part_size() {
        assert_eq!(UploadPurpose::Message.max_parts(), 5);
        assert_eq!(UploadPurpose::Moment.max_parts(), 5);
        assert_eq!(UploadPurpose::Sticker.max_parts(), 1);
        assert_eq!(UploadPurpose::RoomAvatar.max_parts(), 1);
        assert_eq!(
            UploadPurpose::Message.part_plan(6 * 1024 * 1024).unwrap(),
            (5 * 1024 * 1024, 2)
        );
        assert_eq!(
            UploadPurpose::Message.part_plan(25 * 1024 * 1024).unwrap(),
            (5 * 1024 * 1024, 5)
        );
        assert_eq!(
            UploadPurpose::Message.part_plan(1).unwrap(),
            (5 * 1024 * 1024, 1)
        );
        assert_eq!(
            UploadPurpose::Sticker.part_plan(5 * 1024 * 1024).unwrap(),
            (5 * 1024 * 1024, 1)
        );
        assert_eq!(
            UploadPurpose::Sticker
                .part_plan(5 * 1024 * 1024 + 1)
                .unwrap_err(),
            ServiceError::PayloadTooLarge
        );
        assert_eq!(
            UploadPurpose::Message.part_plan(0).unwrap_err(),
            ServiceError::FileEmpty
        );
    }

    #[test]
    fn upload_request_fingerprint_is_stable_and_covers_all_conflict_fields() {
        let request = |name: &str, size: usize, content_type: Option<&str>, key: &str| {
            ObjectInitiateRequest {
                purpose: "message".to_string(),
                name: name.to_string(),
                size: size as u64,
                content_type: content_type.map(str::to_string),
                idempotency_key: key.to_string(),
            }
        };
        let base =
            normalize_initiate_request("multipart", request("a.png", 10, Some("image/png"), "k-1"))
                .unwrap();
        let again =
            normalize_initiate_request("multipart", request("a.png", 10, Some("image/png"), "k-1"))
                .unwrap();
        assert_eq!(base.request_fingerprint, again.request_fingerprint);
        assert_eq!(base.request_fingerprint.len(), 64);
        assert_eq!(base.part_size, Some(5 * 1024 * 1024));
        assert_eq!(base.part_count, Some(1));
        let name =
            normalize_initiate_request("multipart", request("b.png", 10, Some("image/png"), "k-1"))
                .unwrap();
        let size =
            normalize_initiate_request("multipart", request("a.png", 11, Some("image/png"), "k-1"))
                .unwrap();
        let content_type = normalize_initiate_request(
            "multipart",
            request("a.png", 10, Some("image/jpeg"), "k-1"),
        )
        .unwrap();
        let no_content_type =
            normalize_initiate_request("multipart", request("a.png", 10, None, "k-1")).unwrap();
        let form =
            normalize_initiate_request("form", request("a.png", 10, Some("image/png"), "k-1"))
                .unwrap();
        for other in [&name, &size, &content_type, &no_content_type, &form] {
            assert_ne!(base.request_fingerprint, other.request_fingerprint);
        }
        assert_eq!(form.part_size, None);
        assert_eq!(form.part_count, None);
        assert_eq!(
            normalize_initiate_request("multipart", request("", 10, None, "k-1")).unwrap_err(),
            ServiceError::InvalidFilename
        );
        assert_eq!(
            normalize_initiate_request("multipart", request("a.png", 0, None, "k-1")).unwrap_err(),
            ServiceError::FileEmpty
        );
        assert_eq!(
            normalize_initiate_request("multipart", request("a.png", 10, None, "bad key"))
                .unwrap_err(),
            ServiceError::InvalidRequest
        );
        assert_eq!(
            normalize_initiate_request(
                "multipart",
                ObjectInitiateRequest {
                    purpose: "audio".to_string(),
                    ..request("a.png", 10, None, "k-1")
                }
            )
            .unwrap_err(),
            ServiceError::InvalidPurpose
        );
        assert_eq!(
            normalize_initiate_request(
                "multipart",
                request("a.png", 10, Some("bad\nvalue"), "k-1")
            )
            .unwrap_err(),
            ServiceError::InvalidRequest
        );
    }

    #[test]
    fn upload_state_normalization_and_part_helpers_are_bounded() {
        let now = Utc::now();
        assert_eq!(
            effective_upload_state("open", now - ChronoDuration::seconds(1), now),
            "expired"
        );
        assert_eq!(
            effective_upload_state("open", now + ChronoDuration::seconds(1), now),
            "open"
        );
        assert_eq!(
            effective_upload_state("completed", now - ChronoDuration::seconds(1), now),
            "completed"
        );
        assert_eq!(normalize_etag(" \"abc\" "), "abc");
        assert_eq!(expected_part_size(1, 2, 5, 6), 5);
        assert_eq!(expected_part_size(2, 2, 5, 6), 1);
        assert_eq!(expected_part_size(1, 1, 5, 4), 4);
    }
}
