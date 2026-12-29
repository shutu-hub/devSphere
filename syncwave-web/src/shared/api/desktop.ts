import type { SafeImageMime } from '../lib/file-content.ts';
import type { SafeVideoMime } from '../lib/file-content.ts';
import type { AgentApi } from './agent.ts';

export type ServiceId = 'identity' | 'collaboration' | 'realtime' | 'social';
export type Health = {
  serviceId: ServiceId;
  status: 'ok' | 'degraded' | 'unavailable';
  reason: 'response' | 'not_ready' | 'http_error' | 'invalid_response' | 'timeout' | 'network_error' | 'cancelled' | 'busy';
  checks: Partial<Record<'postgres' | 'redis' | 'nats', { status: 'ok' | 'unavailable' | 'timeout'; required: boolean }>>;
  httpStatus?: number;
};
export type AppInfo = { version: string; electronVersion: string; chromiumVersion: string; platform: string; packaged: boolean; endpoints: Record<ServiceId, string> };
export type AuthUser = {
  id: string; username: string; display_name: string; bio: string;
  avatar_url: string | null; created_at: string; updated_at: string;
};
export type AuthError = { code: string; message: string; request_id?: string; status: number };
export type AuthResult = { ok: true; user: AuthUser } | { ok: false; error: AuthError };
export type AuthMeResult =
  | { ok: true; authenticated: true; user: AuthUser }
  | { ok: true; authenticated: false; expired: boolean }
  | { ok: false; error: AuthError };
export type AuthLogoutResult = { ok: true } | { ok: false; error: AuthError };
export type AuthRegisterInput = { username: string; password: string; display_name?: string };
export type AuthLoginInput = { username: string; password: string };
export type ChatError = {
  code: string;
  message: string;
  request_id?: string;
  reset_scope?: 'sync' | 'room';
  retryable?: boolean;
  status: number;
};
export type ChatRequestInput = {
  method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';
  path: string;
  query?: Record<string, string>;
  body?: unknown;
};
export type ChatResult<T = unknown> =
  | { ok: true; status: number; data: T }
  | { ok: false; error: ChatError };
export type RealtimeState = 'connecting' | 'open' | 'closed' | 'error';
export type RealtimeConnectResult = {
  connectionId: string;
  state: RealtimeState;
  error?: ChatError;
  closeCode?: number;
  closeReason?: string;
};
export type RealtimeFrame = { connectionId: string; frame: string };
export type RtcDisplaySource = { id: string; name: string };
export type PresenceSubscriptionsInput = {
  request_id: string;
  subscribe_user_ids: string[];
  unsubscribe_user_ids: string[];
};
export type PresenceSubscriptionsResult =
  | { ok: true }
  | { ok: false; error: { code: string; message: string } };

export type FileContext =
  | { kind: 'message'; messageId: string }
  | { kind: 'room_avatar'; roomId: string }
  | { kind: 'sticker_favorite' }
  | { kind: 'moment'; momentId: string }
  | { kind: 'moment_cover'; userId: string };
export type ImageContext =
  | FileContext
  | { kind: 'sticker_pack' }
  | { kind: 'owned_upload'; uploadId: string };
export type UploadTarget =
  | 'image'
  | 'file'
  | 'sticker'
  | 'room_avatar'
  | 'moment_image'
  | 'moment_video'
  | 'moment_cover';
export type FileView = {
  id: string;
  name: string;
  content_type: string;
  size: number;
  width: number | null;
  height: number | null;
  duration_ms: number | null;
  has_thumbnail: boolean;
};
export type FileErrorCode =
  | 'invalid_request' | 'cancelled' | 'timeout' | 'network_error' | 'dependency_unavailable'
  | 'file_unavailable' | 'file_too_large' | 'unsupported_media_type' | 'image_invalid'
  | 'image_limit_exceeded' | 'file_empty' | 'invalid_response' | 'unauthorized' | 'busy' | 'save_failed';
export type FileError = { code: FileErrorCode; message: string };
export type UploadEvent =
  | { uploadId: string; type: 'progress'; sent: number; total: number }
  | { uploadId: string; type: 'ready'; file: FileView }
  | { uploadId: string; type: 'failed'; error: FileError; retryable: boolean }
  | { uploadId: string; type: 'cancelled' };
export type PickUploadResult =
  | { status: 'started'; uploadId: string; local: { name: string; size: number } }
  | { status: 'cancelled' }
  | { status: 'error'; error: FileError };
export type RetryUploadResult =
  | { status: 'started'; uploadId: string; local: { name: string; size: number } }
  | { status: 'error'; error: FileError };
export type FileMetadataItemResult =
  | { fileId: string; status: 'ok'; view: FileView }
  | { fileId: string; status: 'unavailable' };
export type FileMetadataResult =
  | { ok: true; items: FileMetadataItemResult[] }
  | { ok: false; error: FileError };
export type StickerPackItem = { file_id: string; title: string; keywords: string[] };
export type StickerPackView = { id: string; slug: string; title: string; items: StickerPackItem[] };
export type StickerPacksResult =
  | { ok: true; packs: StickerPackView[]; nextAfter: string | null }
  | { ok: false; error: FileError };
export type ReadImageResult =
  | { ok: true; mime: SafeImageMime; bytes: ArrayBuffer; size: number }
  | { ok: false; error: FileError };
export type ReadVideoResult =
  | { ok: true; mime: SafeVideoMime; bytes: ArrayBuffer; size: number }
  | { ok: false; error: FileError };
export type SaveFileResult =
  | { status: 'saved' }
  | { status: 'cancelled' }
  | { status: 'failed'; error: FileError };
export type FilesApi = {
  pickUpload(input: { uploadId: string; target: UploadTarget }): Promise<PickUploadResult>;
  retryUpload(input: { uploadId: string; retryOf: string }): Promise<RetryUploadResult>;
  cancelUpload(uploadId: string): Promise<{ ok: true }>;
  onUpload(listener: (event: UploadEvent) => void): () => void;
  readMetadata(input: { items: Array<{ fileId: string; context: FileContext }> }): Promise<FileMetadataResult>;
  listStickerPacks(input: { operationId: string; after: string | null }): Promise<StickerPacksResult>;
  readImage(input: {
    operationId: string;
    fileId: string;
    context: ImageContext;
    variant: 'thumbnail' | 'original';
  }): Promise<ReadImageResult>;
  readVideo(input: {
    operationId: string;
    fileId: string;
    context: FileContext;
  }): Promise<ReadVideoResult>;
  saveFile(input: { operationId: string; fileId: string; context: FileContext }): Promise<SaveFileResult>;
  cancelOperation(operationId: string): Promise<{ ok: true }>;
};
export type DictationUpdate = { id: string } & (
  | { type: 'phase'; phase: 'connecting' | 'recording' | 'finishing' }
  | { type: 'partial' | 'final'; text: string }
  | { type: 'error'; code: string }
  | { type: 'cancelled' }
);
export type DictationPreferenceState = {
  preferences: import('../lib/dictation-preferences').DictationPreferences;
  registered: boolean;
};

declare global {
  interface Window {
    syncwave?: {
      getAppInfo(): Promise<AppInfo>;
      checkHealth(id: ServiceId): Promise<Health>;
      auth: {
        register(input: AuthRegisterInput): Promise<AuthResult>;
        login(input: AuthLoginInput): Promise<AuthResult>;
        me(): Promise<AuthMeResult>;
        logout(): Promise<AuthLogoutResult>;
        onExpired(listener: () => void): () => void;
      };
      chat: {
        request(input: ChatRequestInput): Promise<ChatResult>;
        realtime: {
          connect(): Promise<RealtimeConnectResult>;
          disconnect(): Promise<{ ok: true }>;
          presenceSubscriptions(input: PresenceSubscriptionsInput): Promise<PresenceSubscriptionsResult>;
          onState(listener: (state: RealtimeConnectResult) => void): () => void;
          onFrame(listener: (frame: RealtimeFrame) => void): () => void;
        };
      };
      rtc: {
        available(): Promise<boolean>;
        authorize(callId: string, purpose: 'connect' | 'microphone' | 'camera' | 'speaker'): Promise<
          { ok: true; data: { url: string; token: string; expires_at: string; room_generation: number } | null } | { ok: false; error: ChatError }
        >;
        release(callId: string): Promise<void>;
        microphoneState(callId: string, enabled: boolean): Promise<void>;
        displaySources(callId: string): Promise<RtcDisplaySource[]>;
        prepareDisplay(callId: string, sourceId: string): Promise<boolean>;
      };
      dictation: {
        available(): Promise<boolean>;
        start(id: string): Promise<string | null>;
        stop(id: string): Promise<void>;
        cancel(id: string): Promise<void>;
        copy(id: string): Promise<boolean>;
        discard(id: string): Promise<void>;
        preferences(): Promise<DictationPreferenceState | null>;
        savePreferences(input: DictationPreferenceState['preferences']): Promise<string | null>;
        clearHotkey(): Promise<void>;
        onPreferences(listener: (event: DictationPreferenceState) => void): () => void;
        onHotkey(listener: (event: 'press' | 'release' | 'cancel') => void): () => void;
        onUpdate(listener: (event: DictationUpdate) => void): () => void;
      };
      files: FilesApi;
      agent: AgentApi;
      minimize(): Promise<void>;
      toggleMaximize(): Promise<boolean>;
      close(): Promise<void>;
    };
  }
}

export function desktop() {
  if (!window.syncwave) throw new Error('请通过同频 Electron 桌面窗口运行；浏览器不具备桌面 IPC。');
  return window.syncwave;
}
