use crate::{
    error::ServiceError,
    images::{self, Inspection},
    objects,
    service::{db_error, FilesService},
    store,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{types::Json, PgPool, Postgres, Transaction};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Write},
    path::Path,
};
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_PACK_ITEMS: usize = 24;
const MAX_PAGE_PACKS: i64 = 8;
const MAX_ASSET_BYTES: u64 = 512 * 1024;

#[derive(Debug, Serialize)]
pub(crate) struct StickerPage {
    packs: Vec<StickerPack>,
    next_after: Option<SnowflakeId>,
}

#[derive(Debug, Serialize)]
pub(crate) struct StickerPack {
    id: SnowflakeId,
    slug: String,
    title: String,
    items: Vec<StickerItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StickerItem {
    file_id: SnowflakeId,
    title: String,
    keywords: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct PublishedPack {
    id: SnowflakeId,
    slug: String,
    title: String,
    item_count: i16,
    items: Json<Vec<StickerItem>>,
}

pub(crate) async fn list(
    pool: &PgPool,
    after: Option<SnowflakeId>,
    limit: Option<i64>,
) -> Result<StickerPage, ServiceError> {
    let limit = limit.unwrap_or(4);
    if !(1..=MAX_PAGE_PACKS).contains(&limit) {
        return Err(ServiceError::InvalidRequest);
    }
    let rows = sqlx::query_as::<_, PublishedPack>(
        "WITH page AS (SELECT id, slug, title, item_count FROM sticker_packs \
           WHERE published_at IS NOT NULL AND id > $1 ORDER BY id LIMIT $2) \
         SELECT p.id, p.slug, p.title, p.item_count, \
           COALESCE(jsonb_agg(jsonb_build_object('file_id', i.file_id::text, 'title', i.title, \
             'keywords', i.keywords) ORDER BY i.position) FILTER (WHERE f.id IS NOT NULL), '[]') AS items \
         FROM page p LEFT JOIN sticker_pack_items i ON i.pack_id = p.id \
         LEFT JOIN files f ON f.id = i.file_id AND f.state = 'ready' AND f.purpose = 'sticker' \
           AND f.content_type = 'image/png' AND f.has_thumbnail \
         GROUP BY p.id, p.slug, p.title, p.item_count ORDER BY p.id",
    )
    .bind(after.map(SnowflakeId::get).unwrap_or(0))
    .bind(limit + 1)
    .fetch_all(pool)
    .await
    .map_err(db_error)?;
    let has_more = rows.len() > limit as usize;
    let mut packs = Vec::new();
    for pack in rows.into_iter().take(limit as usize) {
        if pack.items.0.len() != pack.item_count as usize {
            tracing::error!(code = "published_sticker_pack_incomplete", pack_id = %pack.id);
            return Err(ServiceError::Internal);
        }
        packs.push(StickerPack {
            id: pack.id,
            slug: pack.slug,
            title: pack.title,
            items: pack.items.0,
        });
    }
    let next_after = packs.last().filter(|_| has_more).map(|pack| pack.id);
    Ok(StickerPage { packs, next_after })
}

pub(crate) async fn preview_file(
    service: &FilesService,
    file_id: SnowflakeId,
) -> Result<store::FileRow, ServiceError> {
    sqlx::query_as::<_, store::FileRow>(&format!(
        "SELECT {} FROM files WHERE id = $1 AND state = 'ready' AND purpose = 'sticker' \
         AND content_type = 'image/png' AND has_thumbnail AND EXISTS (SELECT 1 FROM sticker_pack_items i \
           JOIN sticker_packs p ON p.id = i.pack_id WHERE i.file_id = $1 AND p.published_at IS NOT NULL)",
        store::FILE_COLUMNS,
    ))
    .bind(file_id).fetch_optional(&service.pool).await.map_err(db_error)?
    .ok_or(ServiceError::FileNotFound)
}

pub(crate) async fn publication_for_reserve(
    tx: &mut Transaction<'_, Postgres>,
    file_id: SnowflakeId,
) -> Result<Option<bool>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE((SELECT p.published_at IS NOT NULL FROM sticker_packs p \
          WHERE p.id = i.pack_id FOR SHARE), false) FROM sticker_pack_items i WHERE i.file_id = $1",
    )
    .bind(file_id)
    .fetch_optional(&mut **tx)
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Manifest {
    license: String,
    upstream_commit: String,
    packs: Vec<PackInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackInput {
    slug: String,
    title: String,
    items: Vec<ItemInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemInput {
    slug: String,
    title: String,
    keywords: Vec<String>,
    path: String,
    sha256: String,
}

fn is_slug(value: &str) -> bool {
    value.len() <= 64
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase())
        })
}

fn is_label(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= 40 && !value.chars().any(char::is_control)
}

fn is_digest(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, SafeError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| SafeError("sticker_catalog_read_failed"))?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err(SafeError("sticker_catalog_invalid_size"));
    }
    Ok(bytes)
}

fn load_manifest(directory: &Path) -> Result<Manifest, SafeError> {
    let bytes = read_bounded(&directory.join("manifest.json"), 64 * 1024)?;
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .map_err(|_| SafeError("sticker_catalog_invalid_manifest"))?;
    if manifest.license != "MIT"
        || !is_digest(&manifest.upstream_commit, 40)
        || manifest.packs.is_empty()
        || manifest.packs.len() > MAX_PAGE_PACKS as usize
    {
        return Err(SafeError("sticker_catalog_invalid_manifest"));
    }
    let mut pack_slugs = BTreeSet::new();
    for pack in &manifest.packs {
        if !is_slug(&pack.slug)
            || !is_label(&pack.title)
            || !pack_slugs.insert(&pack.slug)
            || pack.items.is_empty()
            || pack.items.len() > MAX_PACK_ITEMS
        {
            return Err(SafeError("sticker_catalog_invalid_manifest"));
        }
        let mut item_slugs = BTreeSet::new();
        for item in &pack.items {
            let expected_path = format!("{}/{}.png", pack.slug, item.slug.replace('-', "_"));
            if !is_slug(&item.slug)
                || !item_slugs.insert(&item.slug)
                || !is_label(&item.title)
                || item.keywords.len() > 12
                || !item.keywords.iter().all(|value| is_label(value))
                || !is_digest(&item.sha256, 64)
                || item.path != expected_path
            {
                return Err(SafeError("sticker_catalog_invalid_manifest"));
            }
        }
    }
    let license = read_bounded(&directory.join("LICENSE"), 16 * 1024)?;
    if !std::str::from_utf8(&license).is_ok_and(|text| text.trim_start().starts_with("MIT License"))
    {
        return Err(SafeError("sticker_catalog_invalid_license"));
    }
    Ok(manifest)
}

fn load_asset(path: &Path, sha256: &str) -> Result<(Vec<u8>, images::ImageInspection), SafeError> {
    let bytes = read_bounded(path, MAX_ASSET_BYTES)?;
    if hex::encode(Sha256::digest(&bytes)) != sha256 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(SafeError("sticker_catalog_invalid_asset"));
    }
    let mut image =
        tempfile::NamedTempFile::new().map_err(|_| SafeError("sticker_catalog_read_failed"))?;
    image
        .write_all(&bytes)
        .map_err(|_| SafeError("sticker_catalog_read_failed"))?;
    match images::inspect(image.path(), "sticker.png") {
        Ok(Inspection::SafeImage(decoded))
            if decoded.info.content_type == "image/png"
                && decoded.info.width <= 512
                && decoded.info.height <= 512 =>
        {
            Ok((bytes, decoded))
        }
        _ => Err(SafeError("sticker_catalog_invalid_asset")),
    }
}

async fn prepare_item(
    service: &FilesService,
    pack_id: SnowflakeId,
    position: i16,
    item: &ItemInput,
) -> Result<SnowflakeId, SafeError> {
    let mut tx = service.pool.begin().await.map_err(catalog_db_error)?;
    sqlx::query("SELECT id FROM sticker_packs WHERE id = $1 FOR UPDATE")
        .bind(pack_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(catalog_db_error)?;
    let existing: Option<(SnowflakeId, String, String, Vec<String>, i16)> = sqlx::query_as(
        "SELECT file_id, sha256, title, keywords, position FROM sticker_pack_items \
         WHERE pack_id = $1 AND slug = $2",
    )
    .bind(pack_id)
    .bind(&item.slug)
    .fetch_optional(&mut *tx)
    .await
    .map_err(catalog_db_error)?;
    let file_id = if let Some((file_id, digest, title, keywords, existing_position)) = existing {
        if digest != item.sha256
            || title != item.title
            || keywords != item.keywords
            || existing_position != position
        {
            return Err(SafeError("sticker_catalog_item_conflict"));
        }
        file_id
    } else {
        let file_id = service
            .id_generator
            .next()
            .map_err(|_| SafeError("sticker_catalog_id_failed"))?;
        // Files uses its own generated ID as the catalog-only owner; the ID is
        // outside the Identity namespace. General file reads still require a grant.
        let name = format!("{}.png", item.slug);
        store::insert_uploading_in_tx(&mut tx, file_id, file_id, "sticker", &name)
            .await
            .map_err(catalog_db_error)?;
        sqlx::query(
            "INSERT INTO sticker_pack_items (pack_id, slug, file_id, title, keywords, position, sha256) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(pack_id).bind(&item.slug).bind(file_id).bind(&item.title).bind(&item.keywords)
        .bind(position).bind(&item.sha256).execute(&mut *tx).await.map_err(catalog_db_error)?;
        file_id
    };
    tx.commit().await.map_err(catalog_db_error)?;
    Ok(file_id)
}

fn catalog_db_error(_: sqlx::Error) -> SafeError {
    SafeError("sticker_catalog_database_failed")
}

async fn publish(service: &FilesService, directory: &Path) -> Result<(), SafeError> {
    let manifest = load_manifest(directory)?;
    for pack in &manifest.packs {
        let id = service
            .id_generator
            .next()
            .map_err(|_| SafeError("sticker_catalog_id_failed"))?;
        let count = pack.items.len() as i16;
        sqlx::query(
            "INSERT INTO sticker_packs (id, slug, title, source, license, item_count) \
                     VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (slug) DO NOTHING",
        )
        .bind(id)
        .bind(&pack.slug)
        .bind(&pack.title)
        .bind(&manifest.upstream_commit)
        .bind(&manifest.license)
        .bind(count)
        .execute(&service.pool)
        .await
        .map_err(catalog_db_error)?;
        let pack_id: SnowflakeId = sqlx::query_scalar(
            "SELECT id FROM sticker_packs WHERE slug = $1 AND title = $2 AND source = $3 AND license = $4 AND item_count = $5",
        )
        .bind(&pack.slug).bind(&pack.title).bind(&manifest.upstream_commit).bind(&manifest.license).bind(count)
        .fetch_optional(&service.pool).await.map_err(catalog_db_error)?
        .ok_or(SafeError("sticker_catalog_pack_conflict"))?;
        for (position, item) in pack.items.iter().enumerate() {
            let (bytes, decoded) = load_asset(&directory.join(&item.path), &item.sha256)?;
            let file_id = prepare_item(service, pack_id, position as i16, item).await?;
            let length = bytes.len() as i64;
            let thumbnail = decoded.thumbnail.unwrap_or_else(|| bytes.clone());
            objects::put_bytes(
                service.store.as_ref(),
                &objects::original_path(file_id),
                bytes,
            )
            .await
            .map_err(|_| SafeError("sticker_catalog_object_write_failed"))?;
            objects::put_bytes(
                service.store.as_ref(),
                &objects::thumbnail_path(file_id),
                thumbnail,
            )
            .await
            .map_err(|_| SafeError("sticker_catalog_object_write_failed"))?;
            store::finalize_upload(
                &service.pool,
                file_id,
                "image/png",
                length,
                Some(decoded.info.width as i32),
                Some(decoded.info.height as i32),
                None,
                true,
            )
            .await
            .map_err(catalog_db_error)?;
        }
        let published = sqlx::query(
            "UPDATE sticker_packs p SET published_at = COALESCE(published_at, now()) WHERE id = $1 \
             AND item_count = (SELECT count(*) FROM sticker_pack_items i JOIN files f ON f.id = i.file_id \
               AND f.state = 'ready' AND f.purpose = 'sticker' AND f.content_type = 'image/png' \
               AND f.has_thumbnail WHERE i.pack_id = p.id)",
        )
        .bind(pack_id).execute(&service.pool).await.map_err(catalog_db_error)?;
        if published.rows_affected() != 1 {
            return Err(SafeError("sticker_catalog_pack_incomplete"));
        }
        println!("published sticker pack {} ({count} items)", pack.slug);
    }
    Ok(())
}

pub(crate) async fn run(
    service: &FilesService,
    command: &str,
    value: &str,
) -> Result<(), SafeError> {
    match command {
        "publish" => publish(service, Path::new(value)).await,
        "withdraw" if is_slug(value) => {
            let result =
                sqlx::query("UPDATE sticker_packs SET published_at = NULL WHERE slug = $1")
                    .bind(value)
                    .execute(&service.pool)
                    .await
                    .map_err(catalog_db_error)?;
            if result.rows_affected() == 0 {
                return Err(SafeError("sticker_catalog_pack_not_found"));
            }
            println!("withdrew sticker pack {value}");
            Ok(())
        }
        _ => Err(SafeError(
            "usage: files-sticker-catalog publish <directory> | withdraw <slug>",
        )),
    }
}
