use crate::config::S3Settings;
use bytes::Bytes;
use object_store::{
    aws::AmazonS3Builder, path::Path, Error as ObjectError, GetOptions, GetRange, ObjectStore,
    PutPayload,
};
use std::sync::Arc;
use syncwave_platform::{
    health::{ExternalProbe, ProbeFuture},
    id::SnowflakeId,
    SafeError,
};

pub fn build_store(settings: &S3Settings) -> Result<Arc<dyn ObjectStore>, SafeError> {
    let allow_http = settings.endpoint.starts_with("http://");
    let store = AmazonS3Builder::new()
        .with_bucket_name(&settings.bucket)
        .with_region(&settings.region)
        .with_endpoint(&settings.endpoint)
        .with_access_key_id(&settings.access_key)
        .with_secret_access_key(&settings.secret_key)
        .with_allow_http(allow_http)
        .with_virtual_hosted_style_request(!settings.force_path_style)
        .build()
        .map_err(|_| SafeError("files_object_storage_configuration_failed"))?;
    Ok(Arc::new(store))
}

/// Real read-only bucket/credential probe. Fails when the bucket is missing,
/// credentials are invalid or the endpoint is unreachable. Never creates a bucket.
pub async fn probe(store: &dyn ObjectStore) -> Result<(), SafeError> {
    store
        .list_with_delimiter(None)
        .await
        .map(|_| ())
        .map_err(|_| SafeError("object_storage_probe_failed"))
}

pub fn health_probe(store: Arc<dyn ObjectStore>) -> ExternalProbe {
    ExternalProbe {
        name: "object_storage",
        required: true,
        probe: Arc::new(move || -> ProbeFuture {
            let store = store.clone();
            Box::pin(async move { probe(store.as_ref()).await })
        }),
    }
}

pub fn staging_key(id: SnowflakeId) -> String {
    format!("staging/{id}")
}

pub fn original_key(id: SnowflakeId) -> String {
    format!("original/{id}")
}

pub fn thumbnail_key(id: SnowflakeId) -> String {
    format!("thumbnail/{id}")
}

pub fn staging_path(id: SnowflakeId) -> Path {
    Path::from(staging_key(id))
}

pub fn original_path(id: SnowflakeId) -> Path {
    Path::from(original_key(id))
}

pub fn thumbnail_path(id: SnowflakeId) -> Path {
    Path::from(thumbnail_key(id))
}

pub fn is_not_found(error: &ObjectError) -> bool {
    matches!(error, ObjectError::NotFound { .. })
}

pub async fn object_size(store: &dyn ObjectStore, path: &Path) -> Result<Option<u64>, ObjectError> {
    match store.head(path).await {
        Ok(meta) => Ok(Some(meta.size)),
        Err(error) if is_not_found(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Deletes one of our service-owned objects; a missing object counts as success.
pub async fn delete_object(store: &dyn ObjectStore, path: &Path) -> Result<(), ObjectError> {
    match store.delete(path).await {
        Ok(()) => Ok(()),
        Err(error) if is_not_found(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

pub async fn copy_object(
    store: &dyn ObjectStore,
    from: &Path,
    to: &Path,
) -> Result<(), ObjectError> {
    store.copy(from, to).await
}

pub async fn put_bytes(
    store: &dyn ObjectStore,
    path: &Path,
    bytes: Vec<u8>,
) -> Result<(), ObjectError> {
    store
        .put(path, PutPayload::from(Bytes::from(bytes)))
        .await
        .map(|_| ())
}

/// Opens a byte range for streaming. `range` uses inclusive HTTP bounds already
/// translated to object_store's half-open convention by the caller.
pub async fn get_stream(
    store: &dyn ObjectStore,
    path: &Path,
    range: Option<GetRange>,
) -> Result<
    (
        u64,
        impl futures_util::Stream<Item = Result<Bytes, ObjectError>> + Send + 'static,
    ),
    ObjectError,
> {
    let options = GetOptions {
        range,
        ..Default::default()
    };
    let result = store.get_opts(path, options).await?;
    let size = result.meta.size;
    Ok((size, result.into_stream()))
}
