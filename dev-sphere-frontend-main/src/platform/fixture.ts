import {
  AVATAR_ACCEPT_MIME,
  AVATAR_MAX_BYTES,
  createAppError,
  DEFAULT_PREFERENCES,
  type ApiInputMap,
  type ApiOperation,
  type ApiOutputMap,
  type AvatarUploadInput,
  type AvatarUploadResponse,
  type CaptchaChallenge,
  type DownloadInput,
  type DownloadTask,
  type FavoriteViewDto,
  type FileChooseOptions,
  type FileProgress,
  type FileToken,
  type LoginInput,
  type LogoutResult,
  type RegisterInput,
  type RegisterResult,
  type Preferences,
  type PreferencesPatch,
  type ReminderViewDto,
  type RuntimeInfo,
  type RtcSignalInput,
  type SelectedFile,
  type SendChatInput,
  type SessionSnapshot,
  type StagedFileInput,
  type TaskId,
  type UploadedFile,
  type WindowState
} from '../../shared/contracts'
import type { RealtimeEvent } from '../../shared/protocol'
import {
  FIXTURE_CONVERSATIONS,
  FIXTURE_FRIENDS,
  FIXTURE_GROUP_DETAIL,
  FIXTURE_GROUP_MEMBERS,
  FIXTURE_MESSAGES_FRONTEND,
  FIXTURE_NOTICES,
  FIXTURE_SELF
} from './imFixtureData'
import type { PlatformAdapter } from './types'

const anonymous: SessionSnapshot = {
  status: 'anonymous',
  user: null,
  sessionId: null,
  restoredAt: null,
  ephemeralOnly: true,
  source: 'fixture'
}

let snapshot: SessionSnapshot = { ...anonymous }
let generation = 0
let preferences: Preferences = { ...DEFAULT_PREFERENCES }
const sessionListeners = new Set<(value: SessionSnapshot) => void>()
const realtimeListeners = new Set<(event: RealtimeEvent) => void>()
const progressListeners = new Set<(event: FileProgress) => void>()
const staged = new Map<string, SelectedFile & { blobId?: string }>()
const registeredUsers = new Set<string>(['taken', 'exists'])
let realtimeGeneration = 0
let messageSeq = 40000
let captchaSeq = 0

/** Fixture-only message-action state so the preview can exercise favourites/reminders. */
const fixtureFavorites = new Map<string, FavoriteViewDto>()
const fixtureReminders = new Map<string, ReminderViewDto>()
let fixtureReminderSeq = 1

/** Fixed demo captcha artwork for Fixture — characters are visual sample only. */
function fixtureCaptchaImage(): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="48" viewBox="0 0 160 48">
  <rect width="160" height="48" fill="#f4f7fc"/>
  <path d="M8 12 Q40 4 70 20 T140 10" stroke="#c5d4ea" fill="none" stroke-width="1.5"/>
  <path d="M12 36 Q50 44 90 28 T148 38" stroke="#d7e2f2" fill="none" stroke-width="1.2"/>
  <text x="18" y="32" font-family="Segoe UI, Microsoft YaHei, sans-serif" font-size="22" font-weight="700" letter-spacing="6" fill="#3a4a63">7K9P2</text>
</svg>`
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
}

/** Build a browser-loadable data URL from upload bytes (fixture:// is not valid for <img>). */
function fixtureAvatarDataUrl(bytes: ArrayBuffer, mime: string): string {
  const view = new Uint8Array(bytes)
  // Keep chunks small to stay under Function.apply / spread argument limits.
  const chunk = 0x2000
  let binary = ''
  for (let i = 0; i < view.length; i += chunk) {
    binary += String.fromCharCode(...view.subarray(i, Math.min(i + chunk, view.length)))
  }
  return `data:${mime};base64,${btoa(binary)}`
}

function emitSession(expectedGeneration: number): void {
  if (expectedGeneration !== generation) return
  for (const listener of sessionListeners) listener(snapshot)
}

function emitRealtime(event: RealtimeEvent): void {
  for (const listener of realtimeListeners) listener(event)
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

export function createFixtureAdapter(): PlatformAdapter {
  return {
    kind: 'fixture',
    async getRuntimeInfo(): Promise<RuntimeInfo> {
      return {
        platform: 'fixture',
        appName: 'DevSphere',
        versions: {},
        connectionStatus: 'fixture',
        safeStorageAvailable: false
      }
    },
    window: {
      async minimize(): Promise<void> {
        throw createAppError('unsupported', 'Fixture mode has no native window controls')
      },
      async toggleMaximize(): Promise<void> {
        throw createAppError('unsupported', 'Fixture mode has no native window controls')
      },
      async close(): Promise<void> {
        throw createAppError('unsupported', 'Fixture mode has no native window controls')
      },
      async getState(): Promise<WindowState | null> {
        return null
      },
      onState(): () => void {
        return () => undefined
      }
    },
    session: {
      async restore(): Promise<SessionSnapshot> {
        generation += 1
        snapshot = {
          ...anonymous,
          restoredAt: Date.now(),
          source: 'fixture'
        }
        emitSession(generation)
        return snapshot
      },
      async login(input: LoginInput): Promise<SessionSnapshot> {
        const account = input.account.trim()
        if (!account || !input.password) {
          throw createAppError('invalid_input', '请输入用户名和密码', {
            operation: 'session.login'
          })
        }
        generation += 1
        const current = generation
        snapshot = {
          status: 'authenticated',
          user: {
            id: FIXTURE_SELF.id,
            displayName: FIXTURE_SELF.displayName || `${account} (Fixture)`,
            avatarUrl: FIXTURE_SELF.avatarUrl
          },
          sessionId: `fixture_sess_${account}`,
          restoredAt: Date.now(),
          ephemeralOnly: true,
          source: 'fixture'
        }
        emitSession(current)
        return snapshot
      },
      async logout(): Promise<LogoutResult> {
        generation += 1
        snapshot = {
          ...anonymous,
          restoredAt: Date.now(),
          source: 'fixture'
        }
        emitSession(generation)
        return { ok: true }
      },
      async captcha(): Promise<CaptchaChallenge> {
        captchaSeq += 1
        await delay(40)
        return {
          uuid: `fixture_${captchaSeq}_${crypto.randomUUID()}`,
          imageDataUrl: fixtureCaptchaImage()
        }
      },
      async register(input: RegisterInput): Promise<RegisterResult> {
        const username = input.username.trim()
        if (!username || !input.password) {
          throw createAppError('invalid_input', '请输入用户名和密码', {
            operation: 'session.register'
          })
        }
        if (input.password.length < 6) {
          throw createAppError('invalid_input', '密码至少 6 位', {
            operation: 'session.register'
          })
        }
        await delay(80)
        if (registeredUsers.has(username.toLowerCase())) {
          throw createAppError('conflict', '该用户名已被注册', {
            operation: 'session.register'
          })
        }
        registeredUsers.add(username.toLowerCase())
        return { ok: true, username }
      },
      async listDevices() {
        return [
          {
            sessionId: snapshot.sessionId ?? 'ds_fixture_current',
            userId: snapshot.user?.id ?? FIXTURE_SELF.id,
            deviceId: 'fixture-device',
            deviceName: 'Fixture Desktop',
            current: true,
            createdAt: new Date().toISOString(),
            lastSeenAt: new Date().toISOString()
          }
        ]
      },
      async revokeDevice(sessionId: string) {
        if (sessionId === snapshot.sessionId || sessionId === 'ds_fixture_current') {
          generation += 1
          snapshot = { ...anonymous, restoredAt: Date.now(), source: 'fixture' }
          emitSession(generation)
        }
        return { ok: true as const }
      },
      async uploadAvatar(input: AvatarUploadInput): Promise<AvatarUploadResponse> {
        const operation = 'session.uploadAvatar'
        const expectedGeneration = generation
        const expectedUserId = snapshot.user?.id
        if (snapshot.status !== 'authenticated' || !snapshot.user) {
          throw createAppError('unauthorized', '登录已失效，请重新登录', {
            operation,
            status: 401,
            retryable: false
          })
        }
        const size = Number(input.size) || input.bytes.byteLength
        const mime = (input.mime || '').trim().toLowerCase()
        if (size <= 0 || input.bytes.byteLength <= 0) {
          throw createAppError('FILE_EMPTY', '文件为空，请重新选择图片', {
            operation,
            status: 400
          })
        }
        if (size > AVATAR_MAX_BYTES || input.bytes.byteLength > AVATAR_MAX_BYTES) {
          throw createAppError('FILE_TOO_LARGE', '图片不能超过 5MB', {
            operation,
            status: 413
          })
        }
        if (!(AVATAR_ACCEPT_MIME as readonly string[]).includes(mime)) {
          throw createAppError('UNSUPPORTED_MEDIA_TYPE', '仅支持 JPEG、PNG、WebP 图片', {
            operation,
            status: 415
          })
        }
        await delay(60)
        if (expectedGeneration !== generation || !snapshot.user) {
          throw createAppError('stale_session', '会话已变更，已忽略迟到的头像结果', {
            operation,
            retryable: false
          })
        }
        const userId = snapshot.user.id
        if (expectedUserId && expectedUserId !== userId) {
          throw createAppError('user_mismatch', '头像响应用户与当前登录用户不一致', {
            operation,
            retryable: false
          })
        }
        const headUrl = fixtureAvatarDataUrl(input.bytes, mime)
        const nextUser = { ...snapshot.user, avatarUrl: headUrl }
        generation += 1
        snapshot = {
          ...snapshot,
          user: nextUser,
          restoredAt: Date.now()
        }
        emitSession(generation)
        return { userId, headUrl, user: nextUser }
      },
      onChanged(listener: (value: SessionSnapshot) => void): () => void {
        sessionListeners.add(listener)
        return () => sessionListeners.delete(listener)
      }
    },
    api: {
      async invoke<K extends ApiOperation>(
        operation: K,
        input: ApiInputMap[K]
      ): Promise<ApiOutputMap[K]> {
        return fixtureInvoke(operation, input) as Promise<ApiOutputMap[K]>
      }
    },
    realtime: {
      async start(): Promise<void> {
        realtimeGeneration += 1
        emitRealtime({
          kind: 'connection',
          status: 'connected',
          generation: realtimeGeneration
        })
      },
      async stop(): Promise<void> {
        realtimeGeneration += 1
        emitRealtime({
          kind: 'connection',
          status: 'offline',
          generation: realtimeGeneration,
          reason: 'manual_stop'
        })
      },
      async sendChat(input: SendChatInput): Promise<void> {
        const gen = realtimeGeneration
        await delay(120)
        emitRealtime({
          kind: 'ack',
          generation: gen,
          payload: {
            tempId: input.tempId,
            serverMsgId: `ack_${input.tempId}`,
            serverTs: Date.now()
          }
        })
        await delay(80)
        messageSeq += 1
        emitRealtime({
          kind: 'chat',
          generation: gen,
          raw: {
            fromUser: {
              uid: snapshot.user?.id ?? FIXTURE_SELF.id,
              username: snapshot.user?.displayName ?? '我',
              avatar: snapshot.user?.avatarUrl ?? ''
            },
            message: {
              id: String(messageSeq),
              sendTime: new Date().toISOString(),
              content: input.content,
              type: input.messageType
            },
            roomId:
              input.roomId ||
              (input.roomType === 1 ? input.targetId : findPrivateRoom(input.targetId)),
            tempId: input.tempId
          }
        })
      },
      async sendRtc(_input: RtcSignalInput): Promise<void> {
        // Call signaling is out of Phase B product scope; fixture accepts no-op.
      },
      onEvent(listener: (event: RealtimeEvent) => void): () => void {
        realtimeListeners.add(listener)
        return () => realtimeListeners.delete(listener)
      }
    },
    files: {
      async choose(input: FileChooseOptions): Promise<SelectedFile[]> {
        const token = `fixture_file_${crypto.randomUUID()}`
        const file: SelectedFile = {
          token,
          name: input.accept?.includes('image/*') ? 'screenshot.png' : 'attachment.bin',
          size: 1024,
          mime: input.accept?.includes('image/*') ? 'image/png' : 'application/octet-stream'
        }
        staged.set(token, file)
        return [file]
      },
      async stage(input: StagedFileInput): Promise<SelectedFile> {
        const token = `fixture_stage_${crypto.randomUUID()}`
        const file: SelectedFile = {
          token,
          name: input.name,
          size: input.size,
          mime: input.mime
        }
        staged.set(token, { ...file, blobId: input.blobId })
        return file
      },
      async upload(fileToken: FileToken): Promise<UploadedFile> {
        const file = staged.get(fileToken)
        if (!file) {
          throw createAppError('not_found', 'Staged file not found', { operation: 'files.upload' })
        }
        const taskId = `up_${fileToken}`
        for (const listener of progressListeners) {
          listener({ taskId, token: fileToken, loaded: 50, total: 100, status: 'running' })
        }
        await delay(100)
        for (const listener of progressListeners) {
          listener({ taskId, token: fileToken, loaded: 100, total: 100, status: 'completed' })
        }
        return {
          token: fileToken,
          attachmentId: `att_fixture_${fileToken}`,
          // Fixture images must point at a real bundled asset so previews work.
          url: file.mime.startsWith('image/')
            ? '/design-assets/social/photo-alley.svg'
            : `fixture://uploaded/${encodeURIComponent(file.name)}`,
          name: file.name,
          size: file.size,
          mime: file.mime,
          sha256: 'fixture-sha256'
        }
      },
      async download(input: DownloadInput): Promise<DownloadTask> {
        return {
          taskId: `dl_${crypto.randomUUID()}`,
          status: 'completed',
          pathHint: input.suggestedName ?? 'download.bin'
        }
      },
      async cancel(_taskId: TaskId): Promise<void> {
        // no-op in fixture
      },
      onProgress(listener: (event: FileProgress) => void): () => void {
        progressListeners.add(listener)
        return () => progressListeners.delete(listener)
      }
    },
    preferences: {
      async get(): Promise<Preferences> {
        return { ...preferences }
      },
      async update(patch: PreferencesPatch): Promise<Preferences> {
        preferences = { ...preferences, ...patch }
        return { ...preferences }
      }
    }
  }
}

function findPrivateRoom(userId: string): string {
  const found = FIXTURE_CONVERSATIONS.find((c) => c.type === 2 && c.userId === userId)
  return found?.id ?? userId
}

async function fixtureInvoke<K extends ApiOperation>(
  operation: K,
  input: ApiInputMap[K]
): Promise<ApiOutputMap[K]> {
  switch (operation) {
    case 'rooms.list':
      return {
        records: FIXTURE_CONVERSATIONS,
        total: FIXTURE_CONVERSATIONS.length,
        size: 50,
        current: 1,
        pages: 1
      } as ApiOutputMap[K]
    case 'rooms.detail': {
      const roomId = (input as ApiInputMap['rooms.detail']).roomId
      const room = FIXTURE_CONVERSATIONS.find((c) => c.id === roomId)
      if (!room) throw createAppError('not_found', 'Room not found')
      return room as ApiOutputMap[K]
    }
    case 'rooms.hide':
    case 'rooms.delete':
    case 'rooms.read':
    case 'messages.recall':
    case 'messages.clear':
    case 'contacts.applyFriend':
    case 'contacts.remark':
    case 'contacts.delete':
    case 'groups.update':
    case 'groups.invite':
    case 'groups.kick':
    case 'groups.quit':
    case 'notifications.read':
    case 'notifications.handle':
      return { ok: true } as ApiOutputMap[K]
    case 'messages.send': {
      const send = input as ApiInputMap['messages.send']
      messageSeq += 1
      return {
        fromUser: {
          uid: snapshot.user?.id ?? FIXTURE_SELF.id,
          username: snapshot.user?.displayName ?? '我',
          avatar: snapshot.user?.avatarUrl ?? ''
        },
        message: {
          id: String(messageSeq),
          sendTime: new Date().toISOString(),
          content: send.body.text ?? send.body.code ?? '',
          type: send.kind === 'IMAGE' ? 3 : send.kind === 'FILE' ? 6 : 1
        },
        roomId: send.roomId,
        tempId: send.clientMessageId
      } as ApiOutputMap[K]
    }
    case 'messages.history': {
      const { roomId, cursor } = input as ApiInputMap['messages.history']
      const all =
        roomId === '20001'
          ? FIXTURE_MESSAGES_FRONTEND
          : FIXTURE_MESSAGES_FRONTEND.filter((m) => m.roomId === roomId).slice(0, 1)
      if (cursor) {
        return { records: [], nextCursor: null, hasMore: false } as unknown as ApiOutputMap[K]
      }
      return {
        records: all,
        nextCursor: all.length ? 'cursor-end' : null,
        hasMore: false
      } as ApiOutputMap[K]
    }
    case 'messages.search': {
      const { keyword } = input as ApiInputMap['messages.search']
      const hits = FIXTURE_MESSAGES_FRONTEND.filter((m) =>
        String(m.message.content).toLowerCase().includes(keyword.toLowerCase())
      )
      return hits as ApiOutputMap[K]
    }
    case 'messages.delete': {
      const { messageId } = input as ApiInputMap['messages.delete']
      return { messageId: String(messageId), deleted: true } as ApiOutputMap[K]
    }
    case 'messages.batchDelete': {
      const { messageIds } = input as ApiInputMap['messages.batchDelete']
      return {
        deleted: messageIds.map((id) => String(id)),
        missing: [],
        denied: []
      } as unknown as ApiOutputMap[K]
    }
    case 'messages.forward': {
      const { messageIds, targetRoomIds } = input as ApiInputMap['messages.forward']
      return {
        results: targetRoomIds.map((targetRoomId) => ({
          targetRoomId: String(targetRoomId),
          messageIds: messageIds.map((id) => String(id))
        })),
        skipped: []
      } as unknown as ApiOutputMap[K]
    }
    case 'messages.translate': {
      const value = input as ApiInputMap['messages.translate']
      return {
        messageId: String(value.messageId),
        targetLanguage: value.targetLanguage,
        sourceLanguage: 'zh-CN',
        translatedText: `（${value.targetLanguage} 示例译文）`,
        provider: 'fixture',
        cached: false,
        messageVersion: '1'
      } as ApiOutputMap[K]
    }
    case 'favorites.create': {
      const value = input as ApiInputMap['favorites.create']
      const favorite: FavoriteViewDto = {
        messageId: String(value.messageId),
        roomId: String(value.roomId),
        createdAt: new Date().toISOString(),
        status: 'OK',
        message: {
          snippet: '已收藏的消息',
          createdAt: new Date().toISOString()
        }
      }
      fixtureFavorites.set(favorite.messageId, favorite)
      return favorite as ApiOutputMap[K]
    }
    case 'favorites.remove': {
      const { messageId } = input as ApiInputMap['favorites.remove']
      const removed = fixtureFavorites.delete(String(messageId))
      return { messageId: String(messageId), removed } as ApiOutputMap[K]
    }
    case 'favorites.list': {
      const items = [...fixtureFavorites.values()]
      return {
        items,
        nextCursor: null,
        hasMore: false,
        upperBound: null
      } as ApiOutputMap[K]
    }
    case 'reminders.create': {
      const value = input as ApiInputMap['reminders.create']
      const reminderId = `rem_fixture_${fixtureReminderSeq++}`
      const reminder: ReminderViewDto = {
        reminderId,
        roomId: String(value.roomId),
        messageId: String(value.messageId),
        remindAt: value.remindAt,
        status: 'PENDING',
        createdAt: new Date().toISOString()
      }
      fixtureReminders.set(reminderId, reminder)
      return reminder as ApiOutputMap[K]
    }
    case 'reminders.cancel': {
      const { reminderId } = input as ApiInputMap['reminders.cancel']
      const current = fixtureReminders.get(String(reminderId))
      if (!current) throw createAppError('REMINDER_NOT_FOUND', '提醒不存在', { status: 404 })
      fixtureReminders.set(current.reminderId, { ...current, status: 'CANCELLED' })
      return { reminderId: current.reminderId, cancelled: true } as ApiOutputMap[K]
    }
    case 'reminders.list': {
      const filter = (input as ApiInputMap['reminders.list']).status
      const items = [...fixtureReminders.values()].filter(
        (item) => !filter || item.status === filter
      )
      return { items, nextCursor: null, hasMore: false, upperBound: null } as ApiOutputMap[K]
    }
    case 'contacts.list':
      return FIXTURE_FRIENDS as ApiOutputMap[K]
    case 'contacts.searchAddable':
      return {
        roomId: '20099',
        uid: '10099',
        avatar: '',
        name: (input as ApiInputMap['contacts.searchAddable']).query,
        friendTarget: 0,
        type: 2
      } as ApiOutputMap[K]
    case 'groups.create':
      return { roomId: '20999' } as ApiOutputMap[K]
    case 'groups.detail':
      return FIXTURE_GROUP_DETAIL as ApiOutputMap[K]
    case 'groups.members':
      return FIXTURE_GROUP_MEMBERS as ApiOutputMap[K]
    case 'notifications.list':
      return FIXTURE_NOTICES as ApiOutputMap[K]
    case 'session.profile':
      return {
        user: {
          id: snapshot.user?.id ?? FIXTURE_SELF.id,
          displayName: snapshot.user?.displayName ?? FIXTURE_SELF.displayName,
          avatarUrl: snapshot.user?.avatarUrl
        }
      } as ApiOutputMap[K]
    case 'session.updateProfile': {
      const patch = input as ApiInputMap['session.updateProfile']
      if (snapshot.user) {
        snapshot = {
          ...snapshot,
          user: {
            ...snapshot.user,
            displayName: patch.displayName ?? snapshot.user.displayName,
            avatarUrl: patch.avatarUrl ?? snapshot.user.avatarUrl
          }
        }
        emitSession(generation)
      }
      return { user: snapshot.user! } as ApiOutputMap[K]
    }
    case 'files.upload': {
      const token = (input as ApiInputMap['files.upload']).fileToken
      const file = staged.get(token)
      if (!file) throw createAppError('not_found', 'Staged file missing')
      return {
        attachmentId: `att_fixture_${token}`,
        url: `fixture://uploaded/${encodeURIComponent(file.name)}`,
        name: file.name,
        size: file.size,
        mime: file.mime,
        sha256: 'fixture-sha256'
      } as ApiOutputMap[K]
    }
    default:
      throw createAppError('unsupported', `Fixture missing ${operation}`, {
        operation,
        retryable: false
      })
  }
}
