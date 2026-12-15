/**
 * Shared desktop bridge contracts.
 * No Vue, Pinia, or Electron runtime imports.
 */

import type { RealtimeEvent } from './protocol'

export type PlatformKind = 'electron' | 'web' | 'fixture'
/** @deprecated Prefer PlatformKind */
export type DesktopPlatformKind = PlatformKind

export type ShellVariant =
  | 'im-v5'
  | 'contacts-v1'
  | 'discovery-v9'
  | 'profile-v7'
  | 'host-v7'
  | 'experience-v6'
  | 'agent-v13'
  | 'activity-v10'
  | 'schedule-v14'

export type ConnectionStatus =
  | 'connected'
  | 'connecting'
  | 'offline'
  | 'error'
  | 'unsupported'
  | 'fixture'

export type UserId = string
export type RoomId = string
export type SessionId = string
export type MessageId = string
export type ClientMessageId = string
export type FileToken = string
export type TaskId = string

export interface WindowState {
  isMaximized: boolean
  isMinimized: boolean
  isFullScreen: boolean
  bounds: {
    x: number
    y: number
    width: number
    height: number
  }
}

export interface RuntimeInfo {
  platform: PlatformKind
  appName: string
  versions: {
    electron?: string
    chrome?: string
    node?: string
  }
  connectionStatus: ConnectionStatus
  safeStorageAvailable?: boolean
}

export interface SessionUser {
  id: UserId
  displayName: string
  avatarUrl?: string
}

/** Another user's public-ish profile (auth `user/getById`). */
export interface UserProfileDto {
  id: UserId
  username: string
  displayName: string
  avatarUrl: string
  /** 0 unknown / 1 male / 2 female, matching backend `sys_user.gender`. */
  gender: number
}

/** Desktop avatar upload — JPEG / PNG / WebP, default 5 MiB (backend `im.avatar.max-bytes`). */
export const AVATAR_MAX_BYTES = 5 * 1024 * 1024

export const AVATAR_ACCEPT_MIME = ['image/jpeg', 'image/png', 'image/webp'] as const

export type AvatarAcceptMime = (typeof AVATAR_ACCEPT_MIME)[number]

export interface AvatarUploadInput {
  name: string
  mime: string
  size: number
  /** Raw image bytes transferred over IPC / fixture (not a remote URL). */
  bytes: ArrayBuffer
}

/** Success body of POST /auth/desktop/v1/me/avatar (no Result envelope). */
export interface AvatarUploadResponse {
  userId: string
  headUrl: string
  /** Updated current-user snapshot fields after credential sync. */
  user: SessionUser
}

export interface SessionSnapshot {
  status: 'anonymous' | 'authenticated'
  user: SessionUser | null
  sessionId: SessionId | null
  restoredAt: number | null
  /** true when credentials only live in memory for this launch */
  ephemeralOnly: boolean
  source: PlatformKind
}

export interface LoginInput {
  /** Desktop login page maps this to backend `username`. */
  account: string
  password: string
  /** Required for real backend login (Electron). Optional in Fixture. */
  uuid?: string
  captcha?: string
}

export interface CaptchaChallenge {
  uuid: string
  /** data:image/...;base64,... — never a remote URL */
  imageDataUrl: string
}

/** Narrow public registration input. No roles, dept, or admin fields. */
export interface RegisterInput {
  username: string
  password: string
}

export interface RegisterResult {
  ok: true
  username: string
}

export interface LogoutResult {
  ok: true
}

export interface AppError {
  code: string
  message: string
  retryable: boolean
  status?: number
  operation?: string
  details?: string
  traceId?: string
}

export interface ApiEnvelope<T> {
  code: number
  msg?: string
  data: T
  traceId?: string
}

export type ApiOperation =
  | 'rooms.list'
  | 'rooms.detail'
  | 'rooms.hide'
  | 'rooms.delete'
  | 'rooms.read'
  | 'messages.history'
  | 'messages.send'
  | 'messages.search'
  | 'messages.recall'
  | 'messages.delete'
  | 'messages.batchDelete'
  | 'messages.forward'
  | 'messages.translate'
  | 'favorites.create'
  | 'favorites.remove'
  | 'favorites.list'
  | 'reminders.create'
  | 'reminders.cancel'
  | 'reminders.list'
  | 'messages.clear'
  | 'contacts.list'
  | 'contacts.searchAddable'
  | 'contacts.applyFriend'
  | 'contacts.remark'
  | 'contacts.delete'
  | 'groups.create'
  | 'groups.detail'
  | 'groups.members'
  | 'groups.update'
  | 'groups.invite'
  | 'groups.kick'
  | 'groups.quit'
  | 'notifications.list'
  | 'notifications.read'
  | 'notifications.handle'
  | 'session.profile'
  | 'session.updateProfile'
  | 'users.profile'
  | 'files.upload'
  | 'calls.iceServers'
  | 'calls.create'
  | 'calls.detail'
  | 'calls.accept'
  | 'calls.reject'
  | 'calls.hangup'
  | 'calls.history'

export type ApiInputMap = {
  'rooms.list': { page?: number; limit?: number; cursor?: string | null; filter?: string }
  'rooms.detail': { roomId: RoomId }
  'rooms.hide': { roomId: RoomId; clientMutationId?: string }
  'rooms.delete': { roomId: RoomId }
  'rooms.read': { roomId: RoomId; messageSeq: string }
  'messages.history': { roomId: RoomId; cursor?: string | null; pageSize?: number }
  'messages.send': {
    roomId: RoomId
    clientMessageId: ClientMessageId
    kind: 'TEXT' | 'CODE' | 'IMAGE' | 'FILE'
    body: {
      text?: string | null
      language?: string | null
      code?: string | null
      attachments?: Array<{
        attachmentId: string
        name?: string | null
        mimeType?: string | null
        sizeBytes?: number | string | null
        sha256?: string | null
      }> | null
    }
    replyToMessageId?: MessageId
  }
  'messages.search': { roomId: RoomId; keyword: string; cursor?: string | null }
  'messages.recall': { roomId: RoomId; messageId: MessageId; clientMutationId?: string }
  'messages.delete': { roomId: RoomId; messageId: MessageId }
  'messages.batchDelete': {
    roomId: RoomId
    messageIds: MessageId[]
    clientMutationId?: string
  }
  'messages.forward': {
    sourceRoomId: RoomId
    messageIds: MessageId[]
    targetRoomIds: RoomId[]
    note?: string
    clientMutationId?: string
  }
  'messages.translate': {
    roomId: RoomId
    messageId: MessageId
    targetLanguage: string
    clientRequestId?: string
  }
  'favorites.create': { roomId: RoomId; messageId: MessageId; clientMutationId?: string }
  'favorites.remove': { messageId: MessageId }
  'favorites.list': { cursor?: string | null; limit?: number }
  'reminders.create': {
    roomId: RoomId
    messageId: MessageId
    remindAt: string
    clientMutationId?: string
  }
  'reminders.cancel': { reminderId: string }
  'reminders.list': { status?: ReminderStatusCode; cursor?: string | null; limit?: number }
  'messages.clear': { roomId: RoomId; clientMutationId?: string }
  'contacts.list': Record<string, never>
  'contacts.searchAddable': { query: string }
  'contacts.applyFriend': { userId: UserId; remark?: string }
  'contacts.remark': { friendId: UserId; remark: string }
  'contacts.delete': { friendId: UserId }
  'groups.create': { name: string; userIds: UserId[] }
  'groups.detail': { roomId: RoomId }
  'groups.members': { roomId: RoomId }
  'groups.update': { roomId: RoomId; name: string }
  'groups.invite': { roomId: RoomId; userIds: UserId[] }
  'groups.kick': { roomId: RoomId; uid: UserId }
  'groups.quit': { roomId: RoomId }
  'notifications.list': Record<string, never>
  'notifications.read': { noticeId: string }
  'notifications.handle': { noticeId: string; result: 1 | 2 }
  'session.profile': Record<string, never>
  'session.updateProfile': { displayName?: string; avatarUrl?: string }
  'users.profile': { userId: UserId }
  'files.upload': { fileToken: FileToken }
  'calls.iceServers': Record<string, never>
  'calls.create': {
    scope: CallScopeCode
    calleeUserId?: UserId
    groupId?: string
    callType: CallTypeCode
    clientMutationId?: string
  }
  'calls.detail': { callId: string }
  'calls.accept': { callId: string }
  'calls.reject': { callId: string; reason?: CallEndReasonCode }
  'calls.hangup': { callId: string }
  'calls.history': { cursor?: string | null; limit?: number }
}

export type ConversationDto = {
  id: RoomId
  type: number
  activeTime: string
  content: string
  roomName: string
  avatar: string
  userId: UserId
  unreadNum: number
  memberCount?: number
  /** im/v1 ConversationView latestMessageSeq (string decimal). */
  latestMessageSeq?: string
  readSeq?: string
}

/* ---------------------------------------------------------------------------
 * Calls (im/v1/calls)
 * ------------------------------------------------------------------------- */

export type CallScopeCode = 'P2P' | 'GROUP'
export type CallTypeCode = 'AUDIO' | 'VIDEO'
export type CallStatusCode = 'RINGING' | 'ACTIVE' | 'ENDED'
export type CallEndReasonCode =
  | 'COMPLETED'
  | 'CANCELLED'
  | 'REJECTED'
  | 'MISSED'
  | 'BUSY'
  | 'FAILED'
  | 'LOST'

export type CallParticipantDto = {
  userId: UserId
  role: 'CALLER' | 'CALLEE' | 'MEMBER'
  state: 'INVITED' | 'JOINED' | 'LEFT' | 'REJECTED' | 'MISSED'
  joinedAt?: string
  leftAt?: string
}

export type CallViewDto = {
  callId: string
  scope: CallScopeCode
  roomId: string
  groupId?: string
  callType: CallTypeCode
  status: CallStatusCode
  endReason?: CallEndReasonCode
  initiatorUserId: UserId
  calleeUserId?: UserId
  /** Only meaningful when endReason is COMPLETED. */
  durationSeconds?: number
  startedAt: string
  answeredAt?: string
  endedAt?: string
  participants: CallParticipantDto[]
}

export type CallIceServerDto = {
  urls: string | string[]
  username?: string
  credential?: string
}

export type CallIceServersDto = {
  iceServers: CallIceServerDto[]
  ttlSeconds?: number
}

export type CallHistoryPageDto = {
  items: CallViewDto[]
  nextCursor: string | null
  hasMore: boolean
  upperBound?: string | null
}

export type MessageDto = {
  fromUser: {
    uid: UserId
    username: string
    avatar: string
  }
  message: {
    id: MessageId
    sendTime: string
    content: string
    type: number
  }
  roomId: RoomId
  tempId?: string
  /** im/v1 MessageView messageSeq (string decimal). */
  messageSeq?: string
  /** Quoted-message preview (im/v1 MessageView replyPreview). */
  replyToMessageId?: MessageId
  replyPreview?: ReplyPreviewDto
}

/* ---------------------------------------------------------------------------
 * Message actions (im/v1 messages / favorites / reminders)
 * ------------------------------------------------------------------------- */

/** Quoted-message preview; snippet is empty when the source was recalled/deleted. */
export type ReplyPreviewDto = {
  messageId: MessageId
  fromUserId?: UserId | null
  kind?: string | null
  snippet: string
  recalled: boolean
  deleted: boolean
}

export type MessageTranslationDto = {
  messageId: MessageId
  targetLanguage: string
  sourceLanguage?: string | null
  translatedText: string
  provider?: string | null
  cached: boolean
  messageVersion?: string | null
}

export type BatchDeleteResultDto = {
  deleted: MessageId[]
  missing: MessageId[]
  denied: MessageId[]
}

export type ForwardTargetResultDto = {
  targetRoomId: RoomId
  messageIds: MessageId[]
  error?: string | null
}

export type ForwardSkippedDto = {
  messageId: MessageId
  reason: string
}

export type ForwardResultDto = {
  results: ForwardTargetResultDto[]
  skipped: ForwardSkippedDto[]
}

export type FavoriteStatus = 'OK' | 'EXPIRED'

export type FavoriteViewDto = {
  messageId: MessageId
  roomId: RoomId
  createdAt?: string
  status: FavoriteStatus
  message?: {
    kind?: string
    fromUserId?: UserId
    snippet: string
    createdAt?: string
  }
}

export type ReminderStatusCode = 'PENDING' | 'FIRED' | 'CANCELLED'

export type ReminderViewDto = {
  reminderId: string
  roomId: RoomId
  messageId: MessageId
  remindAt?: string
  status: ReminderStatusCode
  createdAt?: string
  firedAt?: string
}

export type FavoritePageDto = {
  items: FavoriteViewDto[]
  nextCursor: string | null
  hasMore: boolean
  upperBound?: string | null
}

export type ReminderPageDto = {
  items: ReminderViewDto[]
  nextCursor: string | null
  hasMore: boolean
  upperBound?: string | null
}

export type DesktopDeviceSession = {
  sessionId: SessionId
  userId: UserId
  deviceId: string
  deviceName?: string
  createdAt?: string
  lastSeenAt?: string
  current: boolean
}

export type FriendGroupDto = {
  type: number
  typeName: string
  content: Array<{
    uid: UserId
    name: string
    avatar: string
    roomId: RoomId
  }>
}

export type NoticeDto = {
  id: string
  noticeType: number
  title?: string
  content?: string
  readTarget?: number
  processResult?: string
  createTime?: string
  fromUserId?: UserId
  fromUserName?: string
  fromUserAvatar?: string
}

export type GroupDetailDto = {
  roomId: RoomId
  name: string
  avatar: string
  ownerId: UserId
  memberCount: number
}

export type GroupMemberDto = {
  uid: UserId
  username: string
  avatar: string
  isOwner: number
}

export type ApiOutputMap = {
  'rooms.list': {
    records: ConversationDto[]
    total: number
    size: number
    current: number
    pages: number
    nextCursor?: string | null
    hasMore?: boolean
  }
  'rooms.detail': ConversationDto
  'rooms.hide': { ok: true }
  'rooms.delete': { ok: true }
  'rooms.read': { ok: true }
  'messages.history': {
    records: MessageDto[]
    nextCursor: string | null
    hasMore: boolean
  }
  'messages.send': MessageDto
  'messages.search': MessageDto[]
  /** `message` is the post-recall MessageView when the server returns it. */
  'messages.recall': { ok: true; message?: MessageDto }
  'messages.delete': { messageId: MessageId; deleted: boolean }
  'messages.batchDelete': BatchDeleteResultDto
  'messages.forward': ForwardResultDto
  'messages.translate': MessageTranslationDto
  'favorites.create': FavoriteViewDto
  'favorites.remove': { messageId: MessageId; removed: boolean }
  'favorites.list': FavoritePageDto
  'reminders.create': ReminderViewDto
  'reminders.cancel': { reminderId: string; cancelled: boolean }
  'reminders.list': ReminderPageDto
  'messages.clear': { ok: true }
  'contacts.list': FriendGroupDto[]
  'contacts.searchAddable': {
    /** Null/absent until a private room exists (not yet friends). */
    roomId: RoomId | null
    uid: UserId
    avatar: string
    name: string
    friendTarget: number
    type: number
  }
  'contacts.applyFriend': { ok: true }
  'contacts.remark': { ok: true }
  'contacts.delete': { ok: true }
  'groups.create': { roomId: RoomId }
  'groups.detail': GroupDetailDto
  'groups.members': GroupMemberDto[]
  'groups.update': { ok: true }
  'groups.invite': { ok: true }
  'groups.kick': { ok: true }
  'groups.quit': { ok: true }
  'notifications.list': NoticeDto[]
  'notifications.read': { ok: true }
  'notifications.handle': { ok: true }
  'session.profile': { user: SessionUser }
  'session.updateProfile': { user: SessionUser }
  'users.profile': { user: UserProfileDto }
  'files.upload': {
    attachmentId?: string
    url?: string
    name: string
    size: number
    mime?: string
    sha256?: string
  }
  'calls.iceServers': CallIceServersDto
  'calls.create': CallViewDto
  'calls.detail': CallViewDto
  'calls.accept': CallViewDto
  'calls.reject': CallViewDto
  'calls.hangup': CallViewDto
  'calls.history': CallHistoryPageDto
}

export interface SendChatInput {
  /** IM room id (required for WS v2 MESSAGE_SEND / HTTP send). */
  roomId: RoomId
  /** Peer user id; retained for legacy RTC / private addressing. */
  targetId: string
  roomType: 1 | 2
  content: string
  tempId: ClientMessageId
  messageType: number
  kind?: 'TEXT' | 'CODE' | 'IMAGE' | 'FILE'
  body?: ApiInputMap['messages.send']['body']
}

export interface RtcSignalInput {
  targetId: string
  data: string
}

export interface FileChooseOptions {
  multiple?: boolean
  accept?: string[]
}

export interface SelectedFile {
  token: FileToken
  name: string
  size: number
  mime: string
}

export interface StagedFileInput {
  name: string
  size: number
  mime: string
  /** Browser/Fixture may pass a blob id; Electron uses dialog/path staging. */
  blobId?: string
}

export interface UploadedFile {
  token: FileToken
  /** Present for legacy public uploads; IM private attachments use attachmentId. */
  url?: string
  attachmentId?: string
  name: string
  size: number
  mime?: string
  sha256?: string
}

export interface DownloadInput {
  /** Legacy public URL download. Prefer roomId+attachmentId for IM private files. */
  url?: string
  roomId?: RoomId
  attachmentId?: string
  suggestedName?: string
}

export interface DownloadTask {
  taskId: TaskId
  status: 'queued' | 'running' | 'completed' | 'failed' | 'cancelled'
  pathHint?: string
}

export interface FileProgress {
  taskId: TaskId
  token?: FileToken
  loaded: number
  total: number
  status: 'running' | 'completed' | 'failed' | 'cancelled'
  error?: string
}

export interface Preferences {
  sendKey: 'enter' | 'ctrlEnter'
  hideMessagePreview: boolean
  doNotDisturb: boolean
  closeBehavior: 'quit' | 'tray'
  downloadDir?: string
}

export type PreferencesPatch = Partial<Preferences>

export interface DesktopBridge {
  getRuntimeInfo(): Promise<RuntimeInfo>
  window: {
    minimize(): Promise<void>
    toggleMaximize(): Promise<void>
    close(): Promise<void>
    getState(): Promise<WindowState>
    onState(listener: (state: WindowState) => void): () => void
    /** Current global UI zoom factor (1 = 100%). */
    getZoom(): Promise<number>
    /** Apply a global UI zoom factor; returns the clamped value that was applied. */
    setZoom(factor: number): Promise<number>
    onZoomChanged(listener: (factor: number) => void): () => void
  }
  session: {
    restore(): Promise<SessionSnapshot>
    login(input: LoginInput): Promise<SessionSnapshot>
    logout(): Promise<LogoutResult>
    captcha(): Promise<CaptchaChallenge>
    register(input: RegisterInput): Promise<RegisterResult>
    listDevices(): Promise<DesktopDeviceSession[]>
    revokeDevice(sessionId: SessionId): Promise<{ ok: true }>
    /** Multipart upload to POST /auth/desktop/v1/me/avatar; updates persisted session avatar. */
    uploadAvatar(input: AvatarUploadInput): Promise<AvatarUploadResponse>
    onChanged(listener: (snapshot: SessionSnapshot) => void): () => void
  }
  api: {
    invoke<K extends ApiOperation>(
      operation: K,
      input: ApiInputMap[K]
    ): Promise<ApiOutputMap[K]>
  }
  realtime: {
    start(): Promise<void>
    stop(): Promise<void>
    sendChat(input: SendChatInput): Promise<void>
    sendRtc(input: RtcSignalInput): Promise<void>
    onEvent(listener: (event: RealtimeEvent) => void): () => void
  }
  files: {
    choose(input: FileChooseOptions): Promise<SelectedFile[]>
    stage(input: StagedFileInput): Promise<SelectedFile>
    upload(fileToken: FileToken): Promise<UploadedFile>
    download(input: DownloadInput): Promise<DownloadTask>
    cancel(taskId: TaskId): Promise<void>
    onProgress(listener: (event: FileProgress) => void): () => void
  }
  preferences: {
    get(): Promise<Preferences>
    update(patch: PreferencesPatch): Promise<Preferences>
  }
}

export const IPC_CHANNELS = {
  getRuntimeInfo: 'desktop:get-runtime-info',
  windowMinimize: 'desktop:window-minimize',
  windowToggleMaximize: 'desktop:window-toggle-maximize',
  windowClose: 'desktop:window-close',
  windowGetState: 'desktop:window-get-state',
  windowStateChanged: 'desktop:window-state-changed',
  windowGetZoom: 'desktop:window-get-zoom',
  windowSetZoom: 'desktop:window-set-zoom',
  windowZoomChanged: 'desktop:window-zoom-changed',
  sessionRestore: 'desktop:session-restore',
  sessionLogin: 'desktop:session-login',
  sessionLogout: 'desktop:session-logout',
  sessionCaptcha: 'desktop:session-captcha',
  sessionRegister: 'desktop:session-register',
  sessionListDevices: 'desktop:session-list-devices',
  sessionRevokeDevice: 'desktop:session-revoke-device',
  sessionUploadAvatar: 'desktop:session-upload-avatar',
  sessionChanged: 'desktop:session-changed',
  apiInvoke: 'desktop:api-invoke',
  realtimeStart: 'desktop:realtime-start',
  realtimeStop: 'desktop:realtime-stop',
  realtimeSendChat: 'desktop:realtime-send-chat',
  realtimeSendRtc: 'desktop:realtime-send-rtc',
  realtimeEvent: 'desktop:realtime-event',
  filesChoose: 'desktop:files-choose',
  filesStage: 'desktop:files-stage',
  filesUpload: 'desktop:files-upload',
  filesDownload: 'desktop:files-download',
  filesCancel: 'desktop:files-cancel',
  filesProgress: 'desktop:files-progress',
  preferencesGet: 'desktop:preferences-get',
  preferencesUpdate: 'desktop:preferences-update'
} as const

export type IpcChannel = (typeof IPC_CHANNELS)[keyof typeof IPC_CHANNELS]

export const API_OPERATIONS: readonly ApiOperation[] = [
  'rooms.list',
  'rooms.detail',
  'rooms.hide',
  'rooms.delete',
  'rooms.read',
  'messages.history',
  'messages.send',
  'messages.search',
  'messages.recall',
  'messages.delete',
  'messages.batchDelete',
  'messages.forward',
  'messages.translate',
  'favorites.create',
  'favorites.remove',
  'favorites.list',
  'reminders.create',
  'reminders.cancel',
  'reminders.list',
  'messages.clear',
  'contacts.list',
  'contacts.searchAddable',
  'contacts.applyFriend',
  'contacts.remark',
  'contacts.delete',
  'groups.create',
  'groups.detail',
  'groups.members',
  'groups.update',
  'groups.invite',
  'groups.kick',
  'groups.quit',
  'notifications.list',
  'notifications.read',
  'notifications.handle',
  'session.profile',
  'session.updateProfile',
  'users.profile',
  'files.upload'
] as const

export function createAppError(
  code: string,
  message: string,
  extras: Partial<AppError> = {}
): AppError {
  return {
    code,
    message,
    retryable: false,
    ...extras
  }
}

/** Safe UI/log text for thrown AppError plain objects, Error, or unknown. */
export function toErrorMessage(error: unknown, fallback = '未知错误'): string {
  if (error instanceof Error && error.message) return error.message
  if (error && typeof error === 'object' && 'message' in error) {
    const message = (error as { message?: unknown }).message
    if (typeof message === 'string' && message.trim()) return message
  }
  if (typeof error === 'string' && error.trim()) return error
  return fallback
}

export const DEFAULT_PREFERENCES: Preferences = {
  sendKey: 'enter',
  hideMessagePreview: false,
  doNotDisturb: false,
  closeBehavior: 'quit'
}
