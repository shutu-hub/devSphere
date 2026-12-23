import { isOpaqueId, isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';
import { isSafeImageMime, isSafeVideoMime } from '../src/shared/lib/file-content.ts';

export const DEFAULT_FILES_ENDPOINT = 'http://127.0.0.1:17005';
export const MAX_METADATA_ITEMS = 50;
export const MAX_UPLOAD_BYTES = Object.freeze({
  image: 25 * 1024 * 1024,
  file: 25 * 1024 * 1024,
  sticker: 5 * 1024 * 1024,
  room_avatar: 5 * 1024 * 1024,
  moment_image: 25 * 1024 * 1024,
  moment_video: 25 * 1024 * 1024,
  moment_cover: 25 * 1024 * 1024,
});
export const PURPOSE_BY_TARGET = Object.freeze({
  image: 'message',
  file: 'message',
  sticker: 'sticker',
  room_avatar: 'room_avatar',
  moment_image: 'moment',
  moment_video: 'moment',
  moment_cover: 'moment',
});
export const MAX_THUMBNAIL_BYTES = 2 * 1024 * 1024;
export const MAX_ORIGINAL_BYTES = 25 * 1024 * 1024;
export const MAX_VIDEO_BYTES = 25 * 1024 * 1024;
export const MAX_METADATA_RESPONSE_BYTES = 512 * 1024;
export const MAX_GRANT_LENGTH = 8192;
const HANDLE = /^[A-Za-z0-9_-]{16,80}$/;
const ERROR_TEXT = Object.freeze({
  invalid_request: '文件请求无效。',
  cancelled: '操作已取消。',
  timeout: '操作超时，请重试。',
  network_error: '无法连接文件服务，请稍后重试。',
  dependency_unavailable: '文件服务暂时不可用。',
  file_unavailable: '文件不可用。',
  file_too_large: '文件过大。',
  unsupported_media_type: '不支持该文件类型。',
  image_invalid: '图片无法使用。',
  image_limit_exceeded: '图片尺寸或帧数超出限制。',
  file_empty: '文件为空。',
  invalid_response: '文件服务返回了非预期响应。',
  unauthorized: '会话已过期，请重新登录。',
  busy: '文件操作进行中，请稍后重试。',
  save_failed: '无法保存文件。',
});

export function fileError(code) {
  const safe = Object.hasOwn(ERROR_TEXT, code) ? code : 'invalid_request';
  return { code: safe, message: ERROR_TEXT[safe] };
}

export function isRetryableFileError(code) {
  return code === 'network_error' || code === 'timeout' || code === 'dependency_unavailable';
}

export function filesEndpointFromEnv(env) {
  const value = env.SYNCWAVE_FILES_ENDPOINT ?? DEFAULT_FILES_ENDPOINT;
  const url = new URL(value);
  if (url.protocol !== 'http:' || url.hostname !== '127.0.0.1' || url.username || url.password ||
      url.pathname !== '/' || url.search || url.hash || !url.port || Number(url.port) < 1024) {
    throw new Error('Invalid loopback endpoint for files');
  }
  return url.origin;
}

export function isHandle(value) {
  return typeof value === 'string' && HANDLE.test(value);
}

function plainObject(value) {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value) &&
    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null));
}

function exactKeys(value, required, optional = []) {
  if (!plainObject(value)) return false;
  const keys = Object.keys(value);
  return keys.every(key => required.includes(key) || optional.includes(key)) &&
    required.every(key => Object.hasOwn(value, key));
}

export function validateFileContext(value) {
  if (!plainObject(value) || typeof value.kind !== 'string') return null;
  if (value.kind === 'message') {
    if (!exactKeys(value, ['kind', 'messageId']) || !isSnowflakeId(value.messageId)) return null;
    return { kind: 'message', messageId: value.messageId };
  }
  if (value.kind === 'room_avatar') {
    if (!exactKeys(value, ['kind', 'roomId']) || !isSnowflakeId(value.roomId)) return null;
    return { kind: 'room_avatar', roomId: value.roomId };
  }
  if (value.kind === 'sticker_favorite') {
    if (!exactKeys(value, ['kind'])) return null;
    return { kind: 'sticker_favorite' };
  }
  if (value.kind === 'moment') {
    if (!exactKeys(value, ['kind', 'momentId']) || !isSnowflakeId(value.momentId)) return null;
    return { kind: 'moment', momentId: value.momentId };
  }
  if (value.kind === 'moment_cover') {
    if (!exactKeys(value, ['kind', 'userId']) || !isSnowflakeId(value.userId)) return null;
    return { kind: 'moment_cover', userId: value.userId };
  }
  return null;
}

export function validateImageContext(value) {
  if (plainObject(value) && value.kind === 'owned_upload') {
    if (!exactKeys(value, ['kind', 'uploadId']) || !isHandle(value.uploadId)) return null;
    return { kind: 'owned_upload', uploadId: value.uploadId };
  }
  if (exactKeys(value, ['kind']) && value.kind === 'sticker_pack') return { kind: 'sticker_pack' };
  return validateFileContext(value);
}

export function validatePickUploadInput(value) {
  if (!exactKeys(value, ['uploadId', 'target']) || !isHandle(value.uploadId)) return null;
  if (!Object.hasOwn(PURPOSE_BY_TARGET, value.target)) return null;
  return { uploadId: value.uploadId, target: value.target };
}

export function validateRetryUploadInput(value) {
  if (!exactKeys(value, ['uploadId', 'retryOf']) || !isHandle(value.uploadId) || !isHandle(value.retryOf) ||
      value.uploadId === value.retryOf) return null;
  return { uploadId: value.uploadId, retryOf: value.retryOf };
}

export function validateOperationInput(value, keys) {
  if (!exactKeys(value, keys) || !isHandle(value.operationId)) return null;
  return value.operationId;
}

export function validateReadImageInput(value) {
  if (!exactKeys(value, ['operationId', 'fileId', 'context', 'variant']) || !isHandle(value.operationId) ||
      !isSnowflakeId(value.fileId) || !['thumbnail', 'original'].includes(value.variant)) return null;
  const context = validateImageContext(value.context);
  if (!context || (context.kind === 'sticker_pack' && value.variant !== 'thumbnail')) return null;
  return { operationId: value.operationId, fileId: value.fileId, context, variant: value.variant };
}

export function validateStickerPacksInput(value) {
  const operationId = validateOperationInput(value, ['operationId', 'after']);
  if (!operationId || (value.after !== null && !isSnowflakeId(value.after))) return null;
  return { operationId, after: value.after };
}

function catalogLabel(value) {
  return typeof value === 'string' && value.trim() !== '' &&
    Array.from(value).length <= 40 && !/[\u0000-\u001f\u007f-\u009f]/u.test(value);
}

export function parseStickerPacksResponse(value, after) {
  if (!exactKeys(value, ['packs', 'next_after']) || !Array.isArray(value.packs) || value.packs.length > 4 ||
      (value.next_after !== null && !isSnowflakeId(value.next_after))) return null;
  let previous = after === null ? 0n : BigInt(after);
  const packSlugs = new Set();
  const fileIds = new Set();
  for (const pack of value.packs) {
    if (!exactKeys(pack, ['id', 'slug', 'title', 'items']) || !isSnowflakeId(pack.id) || BigInt(pack.id) <= previous ||
        typeof pack.slug !== 'string' || pack.slug.length > 64 || !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(pack.slug) ||
        packSlugs.has(pack.slug) || !catalogLabel(pack.title) || !Array.isArray(pack.items) ||
        pack.items.length < 1 || pack.items.length > 24) return null;
    previous = BigInt(pack.id);
    packSlugs.add(pack.slug);
    for (const item of pack.items) {
      if (!exactKeys(item, ['file_id', 'title', 'keywords']) || !isSnowflakeId(item.file_id) || fileIds.has(item.file_id) ||
          !catalogLabel(item.title) || !Array.isArray(item.keywords) || item.keywords.length > 12 ||
          !item.keywords.every(catalogLabel)) return null;
      fileIds.add(item.file_id);
    }
  }
  if (value.next_after !== null && (value.packs.length !== 4 || value.next_after !== value.packs.at(-1).id)) return null;
  return { packs: value.packs, nextAfter: value.next_after };
}

export function validateReadVideoInput(value) {
  if (!exactKeys(value, ['operationId', 'fileId', 'context']) || !isHandle(value.operationId) ||
      !isSnowflakeId(value.fileId)) return null;
  const context = validateFileContext(value.context);
  if (!context || context.kind !== 'moment') return null;
  return { operationId: value.operationId, fileId: value.fileId, context };
}

export function validateSaveFileInput(value) {
  if (!exactKeys(value, ['operationId', 'fileId', 'context']) || !isHandle(value.operationId) ||
      !isSnowflakeId(value.fileId)) return null;
  const context = validateFileContext(value.context);
  if (!context) return null;
  return { operationId: value.operationId, fileId: value.fileId, context };
}

export function validateMetadataInput(value) {
  if (!exactKeys(value, ['items']) || !Array.isArray(value.items) ||
      value.items.length < 1 || value.items.length > MAX_METADATA_ITEMS) return null;
  const seen = new Set();
  const items = [];
  for (const raw of value.items) {
    if (!exactKeys(raw, ['fileId', 'context']) || !isSnowflakeId(raw.fileId)) return null;
    const context = validateFileContext(raw.context);
    if (!context || seen.has(raw.fileId)) return null;
    seen.add(raw.fileId);
    items.push({ fileId: raw.fileId, context });
  }
  return items;
}

export function validateCancelUploadInput(value) {
  return isHandle(value) ? value : null;
}

export function validateFileView(value) {
  if (!exactKeys(value, ['id', 'name', 'content_type', 'size', 'width', 'height', 'duration_ms', 'has_thumbnail'])) return null;
  if (!isSnowflakeId(value.id) || typeof value.name !== 'string' || value.name.length === 0 ||
      Array.from(value.name).length > 200 || typeof value.content_type !== 'string' ||
      value.content_type.length === 0 || value.content_type.length > 255 ||
      !Number.isSafeInteger(value.size) || value.size <= 0 ||
      (value.width !== null && (!Number.isSafeInteger(value.width) || value.width <= 0)) ||
      (value.height !== null && (!Number.isSafeInteger(value.height) || value.height <= 0)) ||
      (value.duration_ms !== null &&
        (!Number.isSafeInteger(value.duration_ms) || value.duration_ms <= 0)) ||
      typeof value.has_thumbnail !== 'boolean') return null;
  if ((value.width === null) !== (value.height === null)) return null;
  return {
    id: value.id,
    name: value.name,
    content_type: value.content_type,
    size: value.size,
    width: value.width,
    height: value.height,
    duration_ms: value.duration_ms,
    has_thumbnail: value.has_thumbnail,
  };
}

export function parseMetadataResponse(value) {
  if (!plainObject(value) || !Array.isArray(value.files)) return null;
  const views = [];
  for (const raw of value.files) {
    const view = validateFileView(raw);
    if (!view) return null;
    views.push(view);
  }
  return views;
}

export function parseGrantResponse(value) {
  if (!plainObject(value) || !Array.isArray(value.grants)) return null;
  const grants = new Map();
  for (const raw of value.grants) {
    if (!exactKeys(raw, ['file_id', 'grant', 'expires_at']) || !isSnowflakeId(raw.file_id) ||
        typeof raw.grant !== 'string' || raw.grant.length <= 4 || raw.grant.length > MAX_GRANT_LENGTH ||
        !raw.grant.startsWith('v1.') || !/^[A-Za-z0-9._-]+$/.test(raw.grant) ||
        typeof raw.expires_at !== 'string' || raw.expires_at.length === 0 || raw.expires_at.length > 64 ||
        !Number.isFinite(Date.parse(raw.expires_at))) return null;
    if (grants.has(raw.file_id)) return null;
    grants.set(raw.file_id, raw.grant);
  }
  return grants;
}

export function parseErrorCode(text) {
  try {
    const parsed = JSON.parse(text);
    const code = parsed?.error?.code;
    return typeof code === 'string' && code.length <= 128 ? code : null;
  } catch {
    return null;
  }
}

export function uploadErrorFromStatus(status, serverCode) {
  if (status === 413 || serverCode === 'payload_too_large') return fileError('file_too_large');
  if (status === 415 || serverCode === 'unsupported_media_type') return fileError('unsupported_media_type');
  if (serverCode === 'file_empty') return fileError('file_empty');
  if (serverCode === 'image_invalid') return fileError('image_invalid');
  if (serverCode === 'image_limit_exceeded') return fileError('image_limit_exceeded');
  if (status === 401) return fileError('unauthorized');
  if (status >= 500 || serverCode === 'dependency_unavailable' || serverCode === 'internal_error') {
    return fileError('dependency_unavailable');
  }
  return fileError('invalid_request');
}

export function readErrorFromStatus(status, serverCode) {
  if (status === 401 && serverCode !== 'file_grant_expired') return fileError('unauthorized');
  if (status >= 500 || serverCode === 'dependency_unavailable') return fileError('dependency_unavailable');
  if (status === 400) return fileError('invalid_request');
  return fileError('file_unavailable');
}

export function grantErrorFromStatus(status) {
  if (status === 401) return fileError('unauthorized');
  if (status === 400) return fileError('invalid_request');
  if (status >= 500) return fileError('dependency_unavailable');
  return fileError('invalid_request');
}

export function fileMetadataErrorFromStatus(status) {
  if (status === 401) return fileError('unauthorized');
  if (status === 400) return fileError('invalid_request');
  if (status >= 500) return fileError('dependency_unavailable');
  return fileError('invalid_response');
}

export function safeDisplayName(value) {
  const source = typeof value === 'string' && value.length > 0 ? value : '文件';
  let name = Array.from(source)
    .map(character => (/[\u0000-\u001f\u007f/\\:*?"<>|]/.test(character) ? '_' : character))
    .join('')
    .trim();
  if (!name || name === '.' || name === '..') name = '文件';
  if (name.length > 200) name = name.slice(0, 200);
  return name;
}

export function isSafeImageResponseMime(value) {
  if (typeof value !== 'string') return false;
  return isSafeImageMime(value.split(';', 1)[0].trim().toLowerCase());
}

export function isSafeVideoResponseMime(value) {
  if (typeof value !== 'string') return false;
  return isSafeVideoMime(value.split(';', 1)[0].trim().toLowerCase());
}

export function isUploadViewSafeImage(view) {
  return Boolean(view && isSafeImageMime(view.content_type));
}

export function isUploadViewSafeForTarget(target, view) {
  if (!view || typeof view.content_type !== 'string') return false;
  const mime = view.content_type.split(';', 1)[0].trim().toLowerCase();
  if (target === 'moment_video') return isSafeVideoMime(mime);
  if (target === 'moment_image' || target === 'moment_cover' || target === 'image' ||
      target === 'sticker' || target === 'room_avatar') return isSafeImageMime(mime);
  return true;
}

export function opaqueUploadId(value) {
  return isOpaqueId(value) && HANDLE.test(value);
}
