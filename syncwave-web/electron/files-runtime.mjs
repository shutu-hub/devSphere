import fs from 'node:fs';
import path from 'node:path';
import { randomBytes } from 'node:crypto';
import { boundedJsonRequest } from './http-policy.mjs';
import {
  MAX_METADATA_RESPONSE_BYTES,
  MAX_ORIGINAL_BYTES,
  MAX_THUMBNAIL_BYTES,
  MAX_UPLOAD_BYTES,
  MAX_VIDEO_BYTES,
  PURPOSE_BY_TARGET,
  fileError,
  fileMetadataErrorFromStatus,
  grantErrorFromStatus,
  isHandle,
  isRetryableFileError,
  isSafeImageResponseMime,
  isSafeVideoResponseMime,
  isUploadViewSafeForTarget,
  parseErrorCode,
  parseGrantResponse,
  parseMetadataResponse,
  parseStickerPacksResponse,
  readErrorFromStatus,
  safeDisplayName,
  uploadErrorFromStatus,
  validateFileView,
  validateMetadataInput,
  validatePickUploadInput,
  validateReadImageInput,
  validateReadVideoInput,
  validateRetryUploadInput,
  validateSaveFileInput,
  validateStickerPacksInput,
} from './files-policy.mjs';
import { readFileBuffer, readFileToPath, uploadFileRequest } from './files-http.mjs';

const IMAGE_FILTERS = [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp'] }];
const VIDEO_FILTERS = [{ name: '视频', extensions: ['mp4', 'webm'] }];
const TARGET_DIALOG = Object.freeze({
  image: { title: '选择图片', filters: IMAGE_FILTERS },
  file: { title: '选择文件' },
  sticker: { title: '选择图片', filters: IMAGE_FILTERS },
  room_avatar: { title: '选择图片', filters: IMAGE_FILTERS },
  moment_image: { title: '选择图片', filters: IMAGE_FILTERS },
  moment_video: { title: '选择视频', filters: VIDEO_FILTERS },
  moment_cover: { title: '选择封面图片', filters: IMAGE_FILTERS },
});
const MAX_TEMP = 25 * 1024 * 1024;

function parseJson(text) {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

function contextBody(context) {
  if (context.kind === 'message') return { kind: 'message', message_id: context.messageId };
  if (context.kind === 'room_avatar') return { kind: 'room_avatar', room_id: context.roomId };
  if (context.kind === 'sticker_favorite') return { kind: 'sticker_favorite' };
  throw new Error('Unsupported file context');
}

function socialContextBody(context) {
  if (context.kind === 'moment') return { kind: 'moment', moment_id: context.momentId };
  if (context.kind === 'moment_cover') return { kind: 'moment_cover', user_id: context.userId };
  throw new Error('Unsupported social file context');
}

export class FilesRuntime {
  constructor({
    endpoint,
    collaborationEndpoint,
    socialEndpoint,
    getSession,
    refreshSession,
    emitUpload,
    dialogApi,
    getWindow,
  }) {
    this.endpoint = endpoint;
    this.collaborationEndpoint = collaborationEndpoint;
    this.socialEndpoint = socialEndpoint;
    this.getSession = getSession;
    this.refreshSession = refreshSession;
    this.emitUpload = emitUpload;
    this.dialogApi = dialogApi;
    this.getWindow = getWindow;
    this.uploads = new Map();
    this.operations = new Map();
    this.metadataControllers = new Set();
  }

  cancelAll() {
    for (const task of this.uploads.values()) {
      task.status = 'cancelled';
      try { task.abort.abort(); } catch { /* best effort */ }
    }
    this.uploads.clear();
    for (const controller of this.metadataControllers) {
      try { controller.abort(); } catch { /* best effort */ }
    }
    this.metadataControllers.clear();
    for (const operation of this.operations.values()) {
      try { operation.controller.abort(); } catch { /* best effort */ }
      if (operation.tempPath) {
        void fs.promises.rm(operation.tempPath, { force: true }).catch(() => {});
      }
    }
    this.operations.clear();
  }

  transportError(reason) {
    if (reason === 'timeout') return fileError('timeout');
    if (reason === 'cancelled') return fileError('cancelled');
    if (reason === 'too_large') return fileError('file_too_large');
    if (reason === 'write_failed') return fileError('save_failed');
    if (reason === 'response_too_large') return fileError('invalid_response');
    return fileError('network_error');
  }

  async refreshFor(epoch) {
    const before = this.getSession();
    if (!before || before.epoch !== epoch) return { ok: false, cancelled: true, error: fileError('cancelled') };
    let result;
    try {
      result = await this.refreshSession();
    } catch {
      return { ok: false, error: fileError('dependency_unavailable') };
    }
    if (!result?.ok) {
      const code = result?.error?.code;
      return {
        ok: false,
        error: fileError(code === 'network_error' || code === 'timeout' ? 'dependency_unavailable' : 'unauthorized'),
      };
    }
    const next = this.getSession();
    if (!next || next.epoch !== epoch) return { ok: false, cancelled: true, error: fileError('cancelled') };
    return { ok: true, token: next.accessToken };
  }

  async requestJsonWithAuth(epoch, {
    endpoint, method, path: requestPath, body, signal, deadlineMs, maxResponseBytes,
  }) {
    let session = this.getSession();
    if (!session || session.epoch !== epoch) return { ok: false, error: fileError('cancelled') };
    for (let attempt = 0; attempt < 2; attempt += 1) {
      if (!session || session.epoch !== epoch) return { ok: false, error: fileError('cancelled') };
      const result = await boundedJsonRequest(
        endpoint, method, requestPath, session.accessToken, body, signal,
        { deadlineMs, maxResponseBytes },
      );
      if (result.error) return { ok: false, error: this.transportError(result.error) };
      if (result.status === 401 && attempt === 0) {
        const refreshed = await this.refreshFor(epoch);
        if (!refreshed.ok) return { ok: false, error: refreshed.error };
        session = this.getSession();
        if (!session || session.epoch !== epoch) return { ok: false, error: fileError('cancelled') };
        continue;
      }
      return { ok: true, status: result.status, text: result.text };
    }
    return { ok: false, error: fileError('unauthorized') };
  }

  async acquireGrantGroup(epoch, endpoint, requestPath, body, requested, signal) {
    const result = await this.requestJsonWithAuth(epoch, {
      endpoint,
      method: 'POST',
      path: requestPath,
      body,
      signal,
      deadlineMs: 15000,
      maxResponseBytes: 65536,
    });
    if (!result.ok) return result;
    if (result.status !== 200) return { ok: false, error: grantErrorFromStatus(result.status) };
    const grants = parseGrantResponse(parseJson(result.text));
    if (!grants) return { ok: false, error: fileError('invalid_response') };
    for (const id of grants.keys()) {
      if (!requested.has(id)) return { ok: false, error: fileError('invalid_response') };
    }
    return { ok: true, grants };
  }

  async acquireGrants(epoch, items, signal) {
    const socialItems = items.filter(item =>
      item.context.kind === 'moment' || item.context.kind === 'moment_cover');
    const collaborationItems = items.filter(item =>
      item.context.kind !== 'moment' && item.context.kind !== 'moment_cover');
    const grants = new Map();
    if (collaborationItems.length > 0) {
      const body = {
        items: collaborationItems.map(item => ({ file_id: item.fileId, context: contextBody(item.context) })),
      };
      const result = await this.acquireGrantGroup(
        epoch, this.collaborationEndpoint, '/v1/file-grants', body,
        new Set(collaborationItems.map(item => item.fileId)), signal,
      );
      if (!result.ok) return result;
      for (const [id, grant] of result.grants) grants.set(id, grant);
    }
    if (socialItems.length > 0) {
      if (typeof this.socialEndpoint !== 'string') return { ok: false, error: fileError('dependency_unavailable') };
      const body = {
        items: socialItems.map(item => ({
          file_id: item.fileId,
          context: socialContextBody(item.context),
        })),
      };
      const result = await this.acquireGrantGroup(
        epoch, this.socialEndpoint, '/v1/moments/file-grants', body,
        new Set(socialItems.map(item => item.fileId)), signal,
      );
      if (!result.ok) return result;
      for (const [id, grant] of result.grants) grants.set(id, grant);
    }
    return { ok: true, grants };
  }

  emit(task, event) {
    if (this.getSession()?.epoch !== task.sessionEpoch) return;
    this.emitUpload(event);
  }

  async pickUpload(input) {
    const parsed = validatePickUploadInput(input);
    if (!parsed) return { status: 'error', error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { status: 'error', error: fileError('unauthorized') };
    if (this.uploads.has(parsed.uploadId)) return { status: 'error', error: fileError('busy') };
    const epoch = session.epoch;
    const dialogSpec = TARGET_DIALOG[parsed.target];
    if (!dialogSpec) return { status: 'error', error: fileError('invalid_request') };
    const options = {
      title: dialogSpec.title,
      properties: ['openFile'],
      ...(dialogSpec.filters ? { filters: dialogSpec.filters } : {}),
    };
    let selected;
    try {
      selected = await this.dialogApi.showOpenDialog(this.getWindow(), options);
    } catch {
      return { status: 'error', error: fileError('invalid_request') };
    }
    const current = this.getSession();
    if (!current || current.epoch !== epoch) return { status: 'cancelled' };
    if (!selected || selected.canceled) return { status: 'cancelled' };
    if (!Array.isArray(selected.filePaths) || selected.filePaths.length !== 1) {
      return { status: 'cancelled' };
    }
    const filePath = selected.filePaths[0];
    if (typeof filePath !== 'string' || filePath.length === 0) {
      return { status: 'error', error: fileError('invalid_request') };
    }
    let stat;
    try {
      stat = await fs.promises.lstat(filePath);
    } catch {
      return { status: 'error', error: fileError('file_unavailable') };
    }
    if (!stat.isFile()) return { status: 'error', error: fileError('invalid_request') };
    if (!Number.isSafeInteger(stat.size) || stat.size <= 0) return { status: 'error', error: fileError('file_empty') };
    const max = MAX_UPLOAD_BYTES[parsed.target];
    if (stat.size > max) return { status: 'error', error: fileError('file_too_large') };
    const base = safeDisplayName(path.basename(filePath));
    const task = {
      uploadId: parsed.uploadId,
      target: parsed.target,
      purpose: PURPOSE_BY_TARGET[parsed.target],
      filePath,
      localName: base,
      localSize: stat.size,
      status: 'uploading',
      retryable: false,
      sessionEpoch: epoch,
      abort: new AbortController(),
      fileId: null,
    };
    this.uploads.set(task.uploadId, task);
    void this.runUpload(task);
    return {
      status: 'started',
      uploadId: task.uploadId,
      local: { name: base, size: stat.size },
    };
  }

  async retryUpload(input) {
    const parsed = validateRetryUploadInput(input);
    if (!parsed) return { status: 'error', error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { status: 'error', error: fileError('unauthorized') };
    if (this.uploads.has(parsed.uploadId)) return { status: 'error', error: fileError('busy') };
    const previous = this.uploads.get(parsed.retryOf);
    if (!previous || previous.status !== 'failed' || !previous.retryable || typeof previous.filePath !== 'string') {
      return { status: 'error', error: fileError('invalid_request') };
    }
    const epoch = session.epoch;
    const task = {
      uploadId: parsed.uploadId,
      target: previous.target,
      purpose: previous.purpose,
      filePath: previous.filePath,
      localName: previous.localName,
      localSize: previous.localSize,
      status: 'uploading',
      retryable: false,
      sessionEpoch: epoch,
      abort: new AbortController(),
      fileId: null,
    };
    this.uploads.delete(parsed.retryOf);
    this.uploads.set(task.uploadId, task);
    void this.runUpload(task);
    return {
      status: 'started',
      uploadId: task.uploadId,
      local: { name: task.localName, size: task.localSize },
    };
  }

  async runUpload(task) {
    const session = this.getSession();
    if (!session || session.epoch !== task.sessionEpoch) {
      this.uploads.delete(task.uploadId);
      return;
    }
    const result = await uploadFileRequest({
      endpoint: this.endpoint,
      token: session.accessToken,
      purpose: task.purpose,
      filename: task.localName,
      filePath: task.filePath,
      contentLength: task.localSize,
      signal: task.abort.signal,
      onProgress: (sent, total) => {
        if (this.uploads.get(task.uploadId) !== task || task.status !== 'uploading') return;
        this.emit(task, {
          uploadId: task.uploadId,
          type: 'progress',
          sent: Math.max(0, Math.min(Number(sent) || 0, total)),
          total,
        });
      },
    });
    if (this.uploads.get(task.uploadId) !== task) return;
    if (this.getSession()?.epoch !== task.sessionEpoch) {
      this.uploads.delete(task.uploadId);
      return;
    }
    if (result.error) {
      if (result.error === 'cancelled') {
        this.uploads.delete(task.uploadId);
        return;
      }
      const error = this.transportError(result.error);
      this.failUpload(task, error, isRetryableFileError(error.code));
      return;
    }
    if (result.status === 201) {
      const view = validateFileView(parseJson(result.text));
      if (!view) {
        this.failUpload(task, fileError('invalid_response'), false);
        return;
      }
      if (!isUploadViewSafeForTarget(task.target, view)) {
        this.failUpload(task, fileError('unsupported_media_type'), false);
        return;
      }
      task.status = 'ready';
      task.file = view;
      task.fileId = view.id;
      task.filePath = null;
      this.emit(task, { uploadId: task.uploadId, type: 'ready', file: view });
      return;
    }
    const serverCode = parseErrorCode(result.text);
    const error = uploadErrorFromStatus(result.status, serverCode);
    this.failUpload(task, error, isRetryableFileError(error.code));
  }

  failUpload(task, error, retryable) {
    task.status = 'failed';
    task.retryable = retryable;
    if (!retryable) {
      task.filePath = null;
      this.uploads.delete(task.uploadId);
    }
    this.emit(task, {
      uploadId: task.uploadId,
      type: 'failed',
      error,
      retryable,
    });
  }

  cancelFileUpload(uploadId) {
    if (!isHandle(uploadId)) return { ok: true };
    const task = this.uploads.get(uploadId);
    if (!task) return { ok: true };
    const active = task.status === 'uploading';
    this.uploads.delete(uploadId);
    task.status = 'cancelled';
    try { task.abort.abort(); } catch { /* best effort */ }
    if (active) this.emit(task, { uploadId, type: 'cancelled' });
    return { ok: true };
  }

  async readFileMetadata(input) {
    const items = validateMetadataInput(input);
    if (!items) return { ok: false, error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { ok: false, error: fileError('unauthorized') };
    const epoch = session.epoch;
    const controller = new AbortController();
    this.metadataControllers.add(controller);
    try {
      const grantResult = await this.acquireGrants(epoch, items.map(item => ({
        fileId: item.fileId,
        context: item.context,
      })), controller.signal);
      if (!grantResult.ok) return grantResult;
      const granted = [];
      for (const item of items) {
        const grant = grantResult.grants.get(item.fileId);
        if (grant) granted.push({ file_id: item.fileId, grant });
      }
      if (granted.length === 0) {
        return {
          ok: true,
          items: items.map(item => ({ fileId: item.fileId, status: 'unavailable' })),
        };
      }
      const filesResult = await this.requestJsonWithAuth(epoch, {
        endpoint: this.endpoint,
        method: 'POST',
        path: '/v1/files/metadata',
        body: { items: granted },
        signal: controller.signal,
        deadlineMs: 30000,
        maxResponseBytes: MAX_METADATA_RESPONSE_BYTES,
      });
      if (!filesResult.ok) return filesResult;
      if (filesResult.status !== 200) {
        return { ok: false, error: fileMetadataErrorFromStatus(filesResult.status) };
      }
      const views = parseMetadataResponse(parseJson(filesResult.text));
      if (!views) return { ok: false, error: fileError('invalid_response') };
      const byId = new Map();
      for (const view of views) {
        if (!grantResult.grants.has(view.id) || byId.has(view.id)) {
          return { ok: false, error: fileError('invalid_response') };
        }
        byId.set(view.id, view);
      }
      return {
        ok: true,
        items: items.map(item => {
          const view = byId.get(item.fileId);
          return view
            ? { fileId: item.fileId, status: 'ok', view }
            : { fileId: item.fileId, status: 'unavailable' };
        }),
      };
    } finally {
      this.metadataControllers.delete(controller);
    }
  }

  ownedUpload(uploadId, fileId, epoch) {
    if (!isHandle(uploadId)) return null;
    const task = this.uploads.get(uploadId);
    if (!task || task.sessionEpoch !== epoch || task.status !== 'ready' || task.fileId !== fileId) return null;
    return task;
  }

  async listStickerPacks(input) {
    const parsed = validateStickerPacksInput(input);
    if (!parsed) return { ok: false, error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { ok: false, error: fileError('unauthorized') };
    if (this.operations.has(parsed.operationId) ||
        [...this.operations.values()].filter(operation => operation.kind === 'listStickerPacks').length >= 2) {
      return { ok: false, error: fileError('busy') };
    }
    const { epoch } = session;
    const controller = new AbortController();
    const operation = { controller, epoch, kind: 'listStickerPacks' };
    this.operations.set(parsed.operationId, operation);
    try {
      const query = new URLSearchParams({ limit: '4' });
      if (parsed.after) query.set('after', parsed.after);
      const result = await this.requestJsonWithAuth(epoch, {
        endpoint: this.endpoint,
        method: 'GET',
        path: `/v1/sticker-packs?${query}`,
        signal: controller.signal,
        deadlineMs: 10000,
        maxResponseBytes: MAX_METADATA_RESPONSE_BYTES,
      });
      if (controller.signal.aborted || this.getSession()?.epoch !== epoch) {
        return { ok: false, error: fileError('cancelled') };
      }
      if (!result.ok) return result;
      if (result.status !== 200) return { ok: false, error: fileMetadataErrorFromStatus(result.status) };
      const page = parseStickerPacksResponse(parseJson(result.text), parsed.after);
      return page ? { ok: true, ...page } : { ok: false, error: fileError('invalid_response') };
    } finally {
      if (this.operations.get(parsed.operationId) === operation) this.operations.delete(parsed.operationId);
    }
  }

  async readImage(input) {
    const parsed = validateReadImageInput(input);
    if (!parsed) return { ok: false, error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { ok: false, error: fileError('unauthorized') };
    if (this.operations.has(parsed.operationId)) return { ok: false, error: fileError('busy') };
    const epoch = session.epoch;
    const controller = new AbortController();
    const operation = { controller, epoch, kind: 'readImage' };
    this.operations.set(parsed.operationId, operation);
    try {
      const catalog = parsed.context.kind === 'sticker_pack';
      let grant = null;
      if (parsed.context.kind === 'owned_upload') {
        if (!this.ownedUpload(parsed.context.uploadId, parsed.fileId, epoch)) {
          return { ok: false, error: fileError('file_unavailable') };
        }
      } else if (!catalog) {
        const grantResult = await this.acquireGrants(
          epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
        );
        if (!grantResult.ok) return grantResult;
        grant = grantResult.grants.get(parsed.fileId) ?? null;
        if (!grant) return { ok: false, error: fileError('file_unavailable') };
      }
      const maxBytes = catalog ? 512 * 1024
        : parsed.variant === 'thumbnail' ? MAX_THUMBNAIL_BYTES : MAX_ORIGINAL_BYTES;
      const requestPath = catalog
        ? `/v1/sticker-packs/items/${parsed.fileId}/thumbnail`
        : `/v1/files/${parsed.fileId}/${parsed.variant === 'thumbnail' ? 'thumbnail' : 'content'}`;
      let token = session.accessToken;
      let refreshedToken = false;
      let reacquiredGrant = false;
      for (let attempt = 0; attempt < 4; attempt += 1) {
        const live = this.getSession();
        if (!live || live.epoch !== epoch) return { ok: false, error: fileError('cancelled') };
        token = live.accessToken;
        const result = await readFileBuffer({
          endpoint: this.endpoint,
          path: requestPath,
          token,
          grant,
          signal: controller.signal,
          maxBytes,
        });
        if (result.error) return { ok: false, error: this.transportError(result.error) };
        if (result.status === 200) {
          if (!isSafeImageResponseMime(result.contentType) ||
              (catalog && result.contentType.split(';', 1)[0].trim().toLowerCase() !== 'image/png')) {
            return { ok: false, error: fileError('file_unavailable') };
          }
          if (!result.bytes || result.bytes.length === 0) {
            return { ok: false, error: fileError('invalid_response') };
          }
          const mime = result.contentType.split(';', 1)[0].trim().toLowerCase();
          const bytes = result.bytes.buffer.slice(
            result.bytes.byteOffset,
            result.bytes.byteOffset + result.bytes.byteLength,
          );
          return { ok: true, mime, bytes, size: result.bytes.length };
        }
        const serverCode = parseErrorCode(result.text);
        if (result.status === 401 && serverCode === 'file_grant_expired' &&
            parsed.context.kind !== 'owned_upload' && !catalog && !reacquiredGrant) {
          reacquiredGrant = true;
          const again = await this.acquireGrants(
            epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
          );
          if (!again.ok) return again;
          grant = again.grants.get(parsed.fileId) ?? null;
          if (!grant) return { ok: false, error: fileError('file_unavailable') };
          continue;
        }
        if (result.status === 401 && serverCode !== 'file_grant_expired' && !refreshedToken) {
          refreshedToken = true;
          const refreshed = await this.refreshFor(epoch);
          if (!refreshed.ok) return { ok: false, error: refreshed.error };
          continue;
        }
        return { ok: false, error: readErrorFromStatus(result.status, serverCode) };
      }
      return { ok: false, error: fileError('file_unavailable') };
    } finally {
      if (this.operations.get(parsed.operationId) === operation) {
        this.operations.delete(parsed.operationId);
      }
    }
  }

  async readVideo(input) {
    const parsed = validateReadVideoInput(input);
    if (!parsed) return { ok: false, error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { ok: false, error: fileError('unauthorized') };
    if (this.operations.has(parsed.operationId)) return { ok: false, error: fileError('busy') };
    const epoch = session.epoch;
    const controller = new AbortController();
    const operation = { controller, epoch, kind: 'readVideo' };
    this.operations.set(parsed.operationId, operation);
    try {
      const initial = await this.acquireGrants(
        epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
      );
      if (!initial.ok) return { ok: false, error: initial.error };
      let grant = initial.grants.get(parsed.fileId) ?? null;
      if (!grant) return { ok: false, error: fileError('file_unavailable') };
      let refreshedToken = false;
      let reacquiredGrant = false;
      for (let attempt = 0; attempt < 4; attempt += 1) {
        const live = this.getSession();
        if (!live || live.epoch !== epoch) return { ok: false, error: fileError('cancelled') };
        const result = await readFileBuffer({
          endpoint: this.endpoint,
          path: `/v1/files/${parsed.fileId}/content`,
          token: live.accessToken,
          grant,
          signal: controller.signal,
          maxBytes: MAX_VIDEO_BYTES,
        });
        if (result.error) return { ok: false, error: this.transportError(result.error) };
        if (result.status === 200) {
          if (!isSafeVideoResponseMime(result.contentType)) {
            return { ok: false, error: fileError('unsupported_media_type') };
          }
          if (!result.bytes || result.bytes.length === 0) {
            return { ok: false, error: fileError('invalid_response') };
          }
          const mime = result.contentType.split(';', 1)[0].trim().toLowerCase();
          const bytes = result.bytes.buffer.slice(
            result.bytes.byteOffset,
            result.bytes.byteOffset + result.bytes.byteLength,
          );
          return { ok: true, mime, bytes, size: result.bytes.length };
        }
        const serverCode = parseErrorCode(result.text);
        if (result.status === 401 && serverCode === 'file_grant_expired' && !reacquiredGrant) {
          reacquiredGrant = true;
          const again = await this.acquireGrants(
            epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
          );
          if (!again.ok) return { ok: false, error: again.error };
          grant = again.grants.get(parsed.fileId) ?? null;
          if (!grant) return { ok: false, error: fileError('file_unavailable') };
          continue;
        }
        if (result.status === 401 && serverCode !== 'file_grant_expired' && !refreshedToken) {
          refreshedToken = true;
          const refreshed = await this.refreshFor(epoch);
          if (!refreshed.ok) return { ok: false, error: refreshed.error };
          continue;
        }
        return { ok: false, error: readErrorFromStatus(result.status, serverCode) };
      }
      return { ok: false, error: fileError('file_unavailable') };
    } finally {
      if (this.operations.get(parsed.operationId) === operation) {
        this.operations.delete(parsed.operationId);
      }
    }
  }

  async metadataForSave(epoch, fileId, grant, signal) {
    const result = await this.requestJsonWithAuth(epoch, {
      endpoint: this.endpoint,
      method: 'POST',
      path: '/v1/files/metadata',
      body: { items: [{ file_id: fileId, grant }] },
      signal,
      deadlineMs: 30000,
      maxResponseBytes: MAX_METADATA_RESPONSE_BYTES,
    });
    if (!result.ok) return result;
    if (result.status !== 200) {
      const serverCode = parseErrorCode(result.text);
      if (result.status === 401 && serverCode !== 'file_grant_expired') return { ok: false, error: fileError('unauthorized') };
      return { ok: false, error: fileError('file_unavailable') };
    }
    const views = parseMetadataResponse(parseJson(result.text));
    if (!views) return { ok: false, error: fileError('invalid_response') };
    const view = views.find(item => item.id === fileId);
    if (!view || views.length !== 1) return { ok: false, error: fileError('file_unavailable') };
    return { ok: true, view };
  }

  async saveFile(input) {
    const parsed = validateSaveFileInput(input);
    if (!parsed) return { status: 'failed', error: fileError('invalid_request') };
    const session = this.getSession();
    if (!session) return { status: 'failed', error: fileError('unauthorized') };
    if (this.operations.has(parsed.operationId)) return { status: 'failed', error: fileError('busy') };
    const epoch = session.epoch;
    const controller = new AbortController();
    const operation = { controller, epoch, kind: 'saveFile', tempPath: null };
    this.operations.set(parsed.operationId, operation);
    try {
      const initialGrant = await this.acquireGrants(
        epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
      );
      if (!initialGrant.ok) return { status: 'failed', error: initialGrant.error };
      let grant = initialGrant.grants.get(parsed.fileId) ?? null;
      if (!grant) return { status: 'failed', error: fileError('file_unavailable') };
      const metadata = await this.metadataForSave(
        epoch, parsed.fileId, grant, controller.signal,
      );
      if (!metadata.ok) return { status: 'failed', error: metadata.error };
      const safeName = safeDisplayName(metadata.view.name);
      let selected;
      try {
        selected = await this.dialogApi.showSaveDialog(this.getWindow(), {
          title: '保存文件',
          defaultPath: safeName,
        });
      } catch {
        return { status: 'failed', error: fileError('save_failed') };
      }
      if (controller.signal.aborted) return { status: 'cancelled' };
      const live = this.getSession();
      if (!live || live.epoch !== epoch) return { status: 'cancelled' };
      if (!selected || selected.canceled) return { status: 'cancelled' };
      if (typeof selected.filePath !== 'string' || selected.filePath.length === 0) {
        return { status: 'failed', error: fileError('save_failed') };
      }
      const destination = selected.filePath;
      const fresh = await this.acquireGrants(
        epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
      );
      if (!fresh.ok) return { status: 'failed', error: fresh.error };
      grant = fresh.grants.get(parsed.fileId) ?? null;
      if (!grant) return { status: 'failed', error: fileError('file_unavailable') };
      const directory = path.dirname(destination);
      const tempPath = path.join(directory, `.syncwave-${randomBytes(8).toString('hex')}.part`);
      operation.tempPath = tempPath;
      let refreshedToken = false;
      let reacquiredGrant = false;
      let downloaded = false;
      for (let attempt = 0; attempt < 4; attempt += 1) {
        const current = this.getSession();
        if (!current || current.epoch !== epoch) return { status: 'cancelled' };
        await fs.promises.rm(tempPath, { force: true }).catch(() => {});
        const result = await readFileToPath({
          endpoint: this.endpoint,
          path: `/v1/files/${parsed.fileId}/content`,
          token: current.accessToken,
          grant,
          signal: controller.signal,
          destination: tempPath,
          maxBytes: MAX_TEMP,
        });
        if (result.error) {
          if (result.error === 'cancelled' || controller.signal.aborted) return { status: 'cancelled' };
          if (result.error === 'write_failed') return { status: 'failed', error: fileError('save_failed') };
          return { status: 'failed', error: this.transportError(result.error) };
        }
        if (result.status === 200) {
          downloaded = true;
          break;
        }
        const serverCode = parseErrorCode(result.text);
        if (result.status === 401 && serverCode === 'file_grant_expired' && !reacquiredGrant) {
          reacquiredGrant = true;
          const again = await this.acquireGrants(
            epoch, [{ fileId: parsed.fileId, context: parsed.context }], controller.signal,
          );
          if (!again.ok) return { status: 'failed', error: again.error };
          grant = again.grants.get(parsed.fileId) ?? null;
          if (!grant) return { status: 'failed', error: fileError('file_unavailable') };
          continue;
        }
        if (result.status === 401 && serverCode !== 'file_grant_expired' && !refreshedToken) {
          refreshedToken = true;
          const refreshed = await this.refreshFor(epoch);
          if (!refreshed.ok) return { status: 'failed', error: refreshed.error };
          continue;
        }
        return { status: 'failed', error: readErrorFromStatus(result.status, serverCode) };
      }
      if (!downloaded) return { status: 'failed', error: fileError('file_unavailable') };
      if (controller.signal.aborted) return { status: 'cancelled' };
      const still = this.getSession();
      if (!still || still.epoch !== epoch) return { status: 'cancelled' };
      try {
        await fs.promises.copyFile(tempPath, destination);
        await fs.promises.rm(tempPath, { force: true });
        operation.tempPath = null;
      } catch {
        return { status: 'failed', error: fileError('save_failed') };
      }
      return { status: 'saved' };
    } finally {
      if (operation.tempPath) await fs.promises.rm(operation.tempPath, { force: true }).catch(() => {});
      if (this.operations.get(parsed.operationId) === operation) {
        this.operations.delete(parsed.operationId);
      }
    }
  }

  cancelFileOperation(operationId) {
    if (!isHandle(operationId)) return { ok: true };
    const operation = this.operations.get(operationId);
    if (operation) {
      try { operation.controller.abort(); } catch { /* best effort */ }
    }
    return { ok: true };
  }
}
