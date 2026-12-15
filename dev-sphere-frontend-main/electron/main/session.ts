import { randomUUID } from 'node:crypto'
import type {
  AvatarUploadInput,
  AvatarUploadResponse,
  CaptchaChallenge,
  DesktopDeviceSession,
  LoginInput,
  RegisterInput,
  RegisterResult,
  SessionId,
  SessionSnapshot,
  SessionUser
} from '../../shared/contracts'
import { AVATAR_ACCEPT_MIME, AVATAR_MAX_BYTES, createAppError } from '../../shared/contracts'
import { logger } from './logger'
import {
  clearCredentials,
  getOrCreateDeviceId,
  isSafeStorageAvailable,
  loadCredentials,
  loadRuntimeConfig,
  saveCredentials,
  type StoredCredentials
} from './storage'

type SessionListener = (snapshot: SessionSnapshot) => void

type DesktopTokenPair = {
  accessToken: string
  refreshToken: string
  accessExpiresAt?: string
  refreshExpiresAt?: string
  sessionId: string
  userId: string
  deviceId: string
}

type LoginAttempt =
  | { ok: true; credentials: StoredCredentials }
  | {
      ok: false
      reason: 'unavailable' | 'unauthorized' | 'invalid_response'
      message?: string
    }

let memoryCredentials: StoredCredentials | null = null
let ephemeralOnly = false
let sessionGeneration = 0
const listeners = new Set<SessionListener>()

/** Single-flight refresh; same attempt id reused while in flight / for network retries. */
let refreshInFlight: Promise<StoredCredentials> | null = null
let refreshAttemptId = randomUUID()

function toSnapshot(credentials: StoredCredentials | null): SessionSnapshot {
  if (!credentials) {
    return {
      status: 'anonymous',
      user: null,
      sessionId: null,
      restoredAt: null,
      ephemeralOnly: false,
      source: 'electron'
    }
  }
  const user: SessionUser = {
    id: credentials.userId,
    displayName: credentials.displayName,
    avatarUrl: credentials.avatarUrl
  }
  return {
    status: 'authenticated',
    user,
    sessionId: credentials.sessionId,
    restoredAt: Date.now(),
    ephemeralOnly,
    source: 'electron'
  }
}

function emitChanged(): void {
  const snapshot = toSnapshot(memoryCredentials)
  for (const listener of listeners) {
    try {
      listener(snapshot)
    } catch (error) {
      logger.warn('session listener failed', {
        error: error instanceof Error ? error.message : String(error)
      })
    }
  }
}

function newRequestId(): string {
  return randomUUID()
}

function isLegacySuccessCode(code: unknown): boolean {
  return code === 200 || code === 0 || code === '200' || code === '0'
}

function parseDesktopErrorBody(
  body: unknown,
  fallback: string
): { code: string; message: string; retryable: boolean } {
  if (body && typeof body === 'object') {
    const value = body as Record<string, unknown>
    const code = typeof value.code === 'string' ? value.code : ''
    const message =
      (typeof value.message === 'string' && value.message) ||
      (typeof value.msg === 'string' && value.msg) ||
      fallback
    const retryable = value.retryable === true
    if (code === 'AUTH_REQUIRED' || code === 'SESSION_EXPIRED' || code === 'SESSION_REVOKED') {
      return { code: 'unauthorized', message: message || '登录已失效，请重新登录', retryable: false }
    }
    if (typeof value.code === 'number' && value.code !== 200 && value.code !== 0) {
      return {
        code: value.code === 401 || value.code === 400 ? 'unauthorized' : 'unavailable',
        message,
        retryable: value.code >= 500
      }
    }
    if (code) {
      return { code: code.toLowerCase(), message, retryable }
    }
    return { code: 'unavailable', message, retryable }
  }
  return { code: 'unavailable', message: fallback, retryable: true }
}

function sniffImageMime(bytes: Uint8Array): string {
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'image/jpeg'
  }
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    return 'image/png'
  }
  if (bytes.length >= 6 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46) {
    return 'image/gif'
  }
  return 'image/gif'
}

function parseTokenPair(body: unknown): DesktopTokenPair | null {
  if (!body || typeof body !== 'object') return null
  const data = body as Record<string, unknown>
  const accessToken = typeof data.accessToken === 'string' ? data.accessToken : null
  const refreshToken = typeof data.refreshToken === 'string' ? data.refreshToken : null
  const sessionId = typeof data.sessionId === 'string' ? data.sessionId : null
  const deviceId = typeof data.deviceId === 'string' ? data.deviceId : null
  const userId = data.userId
  if (!accessToken || !refreshToken || !sessionId || !deviceId || userId == null) return null
  return {
    accessToken,
    refreshToken,
    sessionId,
    deviceId,
    userId: String(userId),
    accessExpiresAt:
      typeof data.accessExpiresAt === 'string' ? data.accessExpiresAt : undefined,
    refreshExpiresAt:
      typeof data.refreshExpiresAt === 'string' ? data.refreshExpiresAt : undefined
  }
}

function isAccessNearExpiry(credentials: StoredCredentials, skewMs = 60_000): boolean {
  if (!credentials.accessExpiresAt) return false
  const ts = Date.parse(credentials.accessExpiresAt)
  if (Number.isNaN(ts)) return false
  return Date.now() >= ts - skewMs
}

/** Optional UI captcha image — not required by desktop session login. */
export async function fetchCaptchaChallenge(): Promise<CaptchaChallenge> {
  const config = loadRuntimeConfig()
  const uuid = randomUUID()
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 5000)
  try {
    const url = new URL(config.captchaBaseUrl)
    url.searchParams.set('uuid', uuid)
    url.searchParams.set('t', String(Date.now()))
    const response = await fetch(url, { method: 'GET', signal: controller.signal })
    if (!response.ok) {
      throw createAppError('unavailable', '验证码加载失败，点击重试', {
        operation: 'session.captcha',
        status: response.status,
        retryable: true
      })
    }
    const buffer = Buffer.from(await response.arrayBuffer())
    const mime = sniffImageMime(buffer)
    return {
      uuid,
      imageDataUrl: `data:${mime};base64,${buffer.toString('base64')}`
    }
  } catch (error) {
    if (error && typeof error === 'object' && 'code' in error) throw error
    throw createAppError('unavailable', '验证码加载失败，点击重试', {
      operation: 'session.captcha',
      retryable: true
    })
  } finally {
    clearTimeout(timer)
  }
}

async function fetchUserProfile(
  accessToken: string
): Promise<{ displayName: string; avatarUrl?: string; userId?: string } | null> {
  const config = loadRuntimeConfig()
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 4000)
  try {
    const response = await fetch(`${config.authUserBaseUrl}/info`, {
      method: 'GET',
      headers: {
        Authorization: `Bearer ${accessToken}`,
        Accept: 'application/json',
        'X-Request-Id': newRequestId()
      },
      signal: controller.signal
    })
    if (!response.ok) return null
    const body = (await response.json()) as {
      code?: number | string
      data?: Record<string, unknown>
    }
    // Old Result uses numeric 200; some stacks still use 0.
    if (body.code != null && !isLegacySuccessCode(body.code)) return null
    const data = body.data
    if (!data) return null
    const displayName =
      (typeof data.realName === 'string' && data.realName) ||
      (typeof data.username === 'string' && data.username) ||
      (typeof data.userName === 'string' && data.userName) ||
      null
    if (!displayName) return null
    const avatarUrl =
      (typeof data.headUrl === 'string' && data.headUrl) ||
      (typeof data.avatar === 'string' && data.avatar) ||
      (typeof data.userAvatar === 'string' && data.userAvatar) ||
      undefined
    const userId = data.id != null ? String(data.id) : undefined
    return { displayName, avatarUrl, userId }
  } catch {
    return null
  } finally {
    clearTimeout(timer)
  }
}

async function tryDesktopLogin(input: LoginInput): Promise<LoginAttempt> {
  const config = loadRuntimeConfig()
  const deviceId = getOrCreateDeviceId()
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 8000)
  try {
    const response = await fetch(`${config.desktopSessionsBaseUrl}/login`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Accept: 'application/json',
        'X-Request-Id': newRequestId()
      },
      body: JSON.stringify({
        username: input.account.trim(),
        password: input.password,
        deviceId,
        deviceName: 'Windows Desktop'
      }),
      signal: controller.signal
    })

    const text = await response.text()
    let parsed: unknown = null
    if (text) {
      try {
        parsed = JSON.parse(text)
      } catch {
        return { ok: false, reason: 'invalid_response', message: '登录响应无法解析' }
      }
    }

    if (!response.ok) {
      const err = parseDesktopErrorBody(parsed, `登录失败 (HTTP ${response.status})`)
      if (response.status === 401 || response.status === 403 || err.code === 'unauthorized') {
        return { ok: false, reason: 'unauthorized', message: err.message }
      }
      return { ok: false, reason: 'unavailable', message: err.message }
    }

    const pair = parseTokenPair(parsed)
    if (!pair) {
      // Some gateways may still wrap; reject rather than mix with legacy login.
      return { ok: false, reason: 'invalid_response', message: '登录响应缺少会话字段' }
    }

    const profile = await fetchUserProfile(pair.accessToken)
    if (!profile) {
      return {
        ok: false,
        reason: 'invalid_response',
        message: '登录成功但无法获取用户信息，请稍后重试'
      }
    }

    return {
      ok: true,
      credentials: {
        account: input.account.trim(),
        accessToken: pair.accessToken,
        refreshToken: pair.refreshToken,
        sessionId: pair.sessionId,
        deviceId: pair.deviceId || deviceId,
        userId: profile.userId ?? pair.userId,
        displayName: profile.displayName,
        avatarUrl: profile.avatarUrl,
        accessExpiresAt: pair.accessExpiresAt,
        refreshExpiresAt: pair.refreshExpiresAt
      }
    }
  } catch (error) {
    logger.info('Desktop session login unavailable', {
      error: error instanceof Error ? error.message : String(error)
    })
    return {
      ok: false,
      reason: 'unavailable',
      message: '登录服务不可用，请稍后重试'
    }
  } finally {
    clearTimeout(timer)
  }
}

async function doRefresh(credentials: StoredCredentials): Promise<StoredCredentials> {
  const config = loadRuntimeConfig()
  const attemptId = refreshAttemptId
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 8000)
  try {
    const response = await fetch(`${config.desktopSessionsBaseUrl}/refresh`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Accept: 'application/json',
        'X-Request-Id': newRequestId()
      },
      body: JSON.stringify({
        refreshToken: credentials.refreshToken,
        deviceId: credentials.deviceId,
        refreshAttemptId: attemptId
      }),
      signal: controller.signal
    })

    const text = await response.text()
    let parsed: unknown = null
    if (text) {
      try {
        parsed = JSON.parse(text)
      } catch {
        throw createAppError('invalid_response', '刷新响应无法解析', {
          operation: 'session.refresh',
          retryable: true
        })
      }
    }

    if (!response.ok) {
      const err = parseDesktopErrorBody(parsed, '会话已失效，请重新登录')
      throw createAppError(
        err.code === 'unauthorized' ? 'unauthorized' : 'unavailable',
        err.message,
        { operation: 'session.refresh', retryable: err.retryable, status: response.status }
      )
    }

    const pair = parseTokenPair(parsed)
    if (!pair) {
      throw createAppError('invalid_response', '刷新响应缺少会话字段', {
        operation: 'session.refresh',
        retryable: true
      })
    }

    const next: StoredCredentials = {
      ...credentials,
      accessToken: pair.accessToken,
      refreshToken: pair.refreshToken,
      sessionId: pair.sessionId,
      deviceId: pair.deviceId || credentials.deviceId,
      userId: pair.userId || credentials.userId,
      accessExpiresAt: pair.accessExpiresAt,
      refreshExpiresAt: pair.refreshExpiresAt
    }
    // Successful rotation → new attempt id for the next refresh cycle.
    refreshAttemptId = randomUUID()
    return next
  } finally {
    clearTimeout(timer)
  }
}

export async function refreshSessionCredentials(): Promise<StoredCredentials> {
  if (!memoryCredentials?.refreshToken || !memoryCredentials.deviceId) {
    throw createAppError('unauthorized', '没有可刷新的会话', {
      operation: 'session.refresh',
      retryable: false
    })
  }
  if (refreshInFlight) return refreshInFlight
  const current = memoryCredentials
  refreshInFlight = doRefresh(current)
    .then((next) => {
      memoryCredentials = next
      ephemeralOnly = !saveCredentials(next)
      sessionGeneration += 1
      emitChanged()
      return next
    })
    .finally(() => {
      refreshInFlight = null
    })
  return refreshInFlight
}

export function onSessionChanged(listener: SessionListener): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function getSessionSnapshot(): SessionSnapshot {
  return toSnapshot(memoryCredentials)
}

export function getSessionGeneration(): number {
  return sessionGeneration
}

export async function restoreSession(): Promise<SessionSnapshot> {
  const stored = loadCredentials()
  if (!stored) {
    memoryCredentials = null
    ephemeralOnly = false
    sessionGeneration += 1
    emitChanged()
    return toSnapshot(null)
  }

  memoryCredentials = stored
  ephemeralOnly = false

  try {
    if (isAccessNearExpiry(stored)) {
      await refreshSessionCredentials()
    } else {
      const profile = await fetchUserProfile(stored.accessToken)
      if (!profile) {
        await refreshSessionCredentials()
        const after = memoryCredentials
        if (!after) throw createAppError('unauthorized', '会话已失效，请重新登录')
        const again = await fetchUserProfile(after.accessToken)
        if (!again) {
          throw createAppError('unauthorized', '无法验证用户信息，请重新登录')
        }
        memoryCredentials = {
          ...after,
          displayName: again.displayName,
          avatarUrl: again.avatarUrl,
          userId: again.userId ?? after.userId
        }
        ephemeralOnly = !saveCredentials(memoryCredentials)
      } else {
        memoryCredentials = {
          ...stored,
          displayName: profile.displayName,
          avatarUrl: profile.avatarUrl,
          userId: profile.userId ?? stored.userId
        }
      }
    }
  } catch (error) {
    logger.info('Session restore failed; clearing local credentials', {
      error: error instanceof Error ? error.message : String(error)
    })
    memoryCredentials = null
    ephemeralOnly = false
    clearCredentials()
  }

  sessionGeneration += 1
  emitChanged()
  return toSnapshot(memoryCredentials)
}

export async function loginSession(input: LoginInput): Promise<SessionSnapshot> {
  const account = input.account?.trim() ?? ''
  if (!account || !input.password) {
    throw createAppError('invalid_input', '请输入用户名和密码', {
      retryable: false,
      operation: 'session.login'
    })
  }

  // Desktop device-session login does not require captcha (DTO field unused by Service).
  const attempt = await tryDesktopLogin({ ...input, account })
  if (!attempt.ok) {
    if (attempt.reason === 'unauthorized') {
      throw createAppError('unauthorized', attempt.message || '账号或密码错误', {
        retryable: false,
        operation: 'session.login'
      })
    }
    if (attempt.reason === 'invalid_response') {
      throw createAppError('invalid_response', attempt.message || '登录响应不完整', {
        retryable: true,
        operation: 'session.login'
      })
    }
    throw createAppError('unavailable', attempt.message || '登录服务不可用', {
      retryable: true,
      operation: 'session.login'
    })
  }

  memoryCredentials = attempt.credentials
  ephemeralOnly = !saveCredentials(attempt.credentials)
  refreshAttemptId = randomUUID()
  sessionGeneration += 1
  emitChanged()
  return toSnapshot(memoryCredentials)
}

export async function logoutSession(): Promise<{ ok: true }> {
  const token = memoryCredentials?.accessToken
  const config = loadRuntimeConfig()
  if (token) {
    try {
      await fetch(`${config.desktopSessionsBaseUrl}/logout`, {
        method: 'POST',
        headers: {
          Authorization: `Bearer ${token}`,
          'X-Request-Id': newRequestId()
        }
      })
    } catch (error) {
      logger.info('Desktop logout remote call failed; clearing local session anyway', {
        error: error instanceof Error ? error.message : String(error)
      })
    }
  }

  memoryCredentials = null
  ephemeralOnly = false
  sessionGeneration += 1
  clearCredentials()
  emitChanged()
  return { ok: true }
}

/**
 * Public registration via fixed POST {authUserBaseUrl}/save.
 * Does not authenticate. Adapter supplies only ordinary-account fields.
 */
export async function registerAccount(input: RegisterInput): Promise<RegisterResult> {
  const username = input.username?.trim() ?? ''
  if (!username || !input.password) {
    throw createAppError('invalid_input', '请输入用户名和密码', {
      retryable: false,
      operation: 'session.register'
    })
  }
  if (input.password.length < 6) {
    throw createAppError('invalid_input', '密码至少 6 位', {
      retryable: false,
      operation: 'session.register'
    })
  }

  const config = loadRuntimeConfig()
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 10000)
  try {
    const response = await fetch(`${config.authUserBaseUrl}/save`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Accept: 'application/json',
        'X-Request-Id': newRequestId()
      },
      body: JSON.stringify({
        username,
        password: input.password,
        realName: username,
        gender: 2,
        status: 1
      }),
      signal: controller.signal
    })

    if (!response.ok) {
      throw createAppError('unavailable', '注册服务异常，请稍后重试', {
        operation: 'session.register',
        status: response.status,
        retryable: true
      })
    }

    const body = (await response.json()) as { code?: number | string; msg?: string }
    if (body.code != null && !isLegacySuccessCode(body.code)) {
      const msg = body.msg || '注册失败'
      const duplicate =
        msg.includes('存在') ||
        msg.includes('重复') ||
        msg.includes('已注册') ||
        msg.toLowerCase().includes('duplicate') ||
        msg.toLowerCase().includes('unique')
      throw createAppError(
        duplicate ? 'conflict' : 'invalid_input',
        duplicate ? '该用户名已被注册' : msg,
        { operation: 'session.register', retryable: false }
      )
    }

    return { ok: true, username }
  } catch (error) {
    if (error && typeof error === 'object' && 'code' in error) throw error
    const aborted = error instanceof Error && error.name === 'AbortError'
    throw createAppError(
      'unavailable',
      aborted
        ? '注册请求超时，请核对账号是否已创建后再试'
        : '注册服务不可用，请稍后重试',
      { operation: 'session.register', retryable: true }
    )
  } finally {
    clearTimeout(timer)
  }
}

export function getSafeStorageFlag(): boolean {
  return isSafeStorageAvailable()
}

export function getAccessToken(): string | null {
  return memoryCredentials?.accessToken ?? null
}

export function getDesktopSessionMeta(): {
  sessionId: string | null
  deviceId: string | null
} {
  return {
    sessionId: memoryCredentials?.sessionId ?? null,
    deviceId: memoryCredentials?.deviceId ?? null
  }
}

/** Clear local session after revoke / AUTH_REQUIRED / SESSION_EXPIRED. */
export function invalidateSessionForAuthFailure(reason = '登录已失效，请重新登录'): void {
  if (!memoryCredentials) return
  logger.info('Session invalidated', { reason })
  memoryCredentials = null
  ephemeralOnly = false
  sessionGeneration += 1
  clearCredentials()
  emitChanged()
}

export async function listDesktopDevices(): Promise<DesktopDeviceSession[]> {
  const token = memoryCredentials?.accessToken
  if (!token) {
    throw createAppError('unauthorized', 'Not authenticated', {
      operation: 'session.listDevices',
      status: 401
    })
  }
  const config = loadRuntimeConfig()
  const response = await fetch(config.desktopSessionsBaseUrl, {
    method: 'GET',
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: 'application/json',
      'X-Request-Id': newRequestId()
    }
  })
  const text = await response.text()
  let parsed: unknown = null
  if (text) {
    try {
      parsed = JSON.parse(text)
    } catch {
      throw createAppError('protocol_error', 'Invalid devices response', {
        operation: 'session.listDevices'
      })
    }
  }
  if (response.status === 401 || response.status === 403) {
    invalidateSessionForAuthFailure()
    throw createAppError('unauthorized', '登录已失效，请重新登录', {
      operation: 'session.listDevices',
      status: response.status
    })
  }
  if (!response.ok) {
    throw createAppError('http_error', `HTTP ${response.status}`, {
      operation: 'session.listDevices',
      status: response.status,
      retryable: response.status >= 500
    })
  }
  const rows = Array.isArray(parsed) ? parsed : []
  return rows.map((row) => {
    const obj = (row ?? {}) as Record<string, unknown>
    return {
      sessionId: String(obj.sessionId ?? ''),
      userId: String(obj.userId ?? ''),
      deviceId: String(obj.deviceId ?? ''),
      deviceName: obj.deviceName != null ? String(obj.deviceName) : undefined,
      createdAt: obj.createdAt != null ? String(obj.createdAt) : undefined,
      lastSeenAt: obj.lastSeenAt != null ? String(obj.lastSeenAt) : undefined,
      current: Boolean(obj.current)
    }
  }).filter((row) => row.sessionId)
}

export async function revokeDesktopDevice(sessionId: SessionId): Promise<{ ok: true }> {
  const token = memoryCredentials?.accessToken
  if (!token) {
    throw createAppError('unauthorized', 'Not authenticated', {
      operation: 'session.revokeDevice',
      status: 401
    })
  }
  if (!sessionId) {
    throw createAppError('invalid_input', 'Missing sessionId', {
      operation: 'session.revokeDevice'
    })
  }
  const config = loadRuntimeConfig()
  const currentId = memoryCredentials?.sessionId
  const response = await fetch(
    `${config.desktopSessionsBaseUrl}/${encodeURIComponent(sessionId)}/revoke`,
    {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'X-Request-Id': newRequestId()
      }
    }
  )
  if (response.status === 401 || response.status === 403) {
    invalidateSessionForAuthFailure()
    throw createAppError('unauthorized', '登录已失效，请重新登录', {
      operation: 'session.revokeDevice',
      status: response.status
    })
  }
  if (!response.ok && response.status !== 204) {
    throw createAppError('http_error', `HTTP ${response.status}`, {
      operation: 'session.revokeDevice',
      status: response.status,
      retryable: response.status >= 500
    })
  }
  if (sessionId === currentId) {
    memoryCredentials = null
    ephemeralOnly = false
    sessionGeneration += 1
    clearCredentials()
    emitChanged()
  }
  return { ok: true }
}

function isAllowedAvatarMime(mime: string): boolean {
  const normalized = mime.trim().toLowerCase()
  return (AVATAR_ACCEPT_MIME as readonly string[]).includes(normalized)
}

function avatarExtension(name: string, mime: string): string {
  const fromName = name.includes('.') ? name.split('.').pop()?.toLowerCase() : ''
  if (fromName === 'jpg' || fromName === 'jpeg' || fromName === 'png' || fromName === 'webp') {
    return fromName === 'jpg' ? 'jpeg' : fromName
  }
  if (mime === 'image/jpeg') return 'jpeg'
  if (mime === 'image/png') return 'png'
  if (mime === 'image/webp') return 'webp'
  return 'bin'
}

function mapAvatarErrorCode(code: string, fallback: string): string {
  switch (code) {
    case 'FILE_EMPTY':
      return '文件为空，请重新选择图片'
    case 'UNSUPPORTED_MEDIA_TYPE':
      return '仅支持 JPEG、PNG、WebP 图片'
    case 'FILE_TOO_LARGE':
      return '图片不能超过 5MB'
    case 'IMAGE_DECODE_FAILED':
      return '图片损坏或无法解析，请更换文件'
    case 'IMAGE_DIMENSIONS_EXCEEDED':
      return '图片尺寸过大，请压缩后重试'
    case 'ANIMATED_IMAGE_REJECTED':
      return '不支持动态图片，请上传静态图'
    case 'VALIDATION_FAILED':
      return '图片未通过校验，请更换后重试'
    case 'USER_NOT_FOUND':
      return '用户不存在或资料不可用'
    case 'STORAGE_UNAVAILABLE':
      return '存储服务暂不可用，请稍后重试'
    case 'AVATAR_UPDATE_FAILED':
      return '头像已上传但资料保存失败，请稍后重试'
    case 'SERVICE_UNAVAILABLE':
      return '服务暂不可用，请稍后重试'
    case 'AUTH_REQUIRED':
    case 'SESSION_EXPIRED':
    case 'SESSION_REVOKED':
      return '登录已失效，请重新登录'
    default:
      return fallback
  }
}

/**
 * POST /auth/desktop/v1/me/avatar — multipart field `file` only.
 * Success body is raw DesktopAvatarView `{ userId, headUrl }` (no Result envelope).
 */
export async function uploadDesktopAvatar(
  input: AvatarUploadInput
): Promise<AvatarUploadResponse> {
  const operation = 'session.uploadAvatar'
  const expectedGeneration = sessionGeneration
  const expectedUserId = memoryCredentials?.userId

  if (!memoryCredentials?.accessToken) {
    throw createAppError('unauthorized', '登录已失效，请重新登录', {
      operation,
      status: 401,
      retryable: false
    })
  }
  if (!input || typeof input.name !== 'string' || !(input.bytes instanceof ArrayBuffer)) {
    throw createAppError('invalid_input', '无效的头像文件', { operation, retryable: false })
  }

  const size = Number(input.size) || input.bytes.byteLength
  const mime = (input.mime || '').trim().toLowerCase()
  if (size <= 0 || input.bytes.byteLength <= 0) {
    throw createAppError('FILE_EMPTY', '文件为空，请重新选择图片', {
      operation,
      status: 400,
      retryable: false
    })
  }
  if (size > AVATAR_MAX_BYTES || input.bytes.byteLength > AVATAR_MAX_BYTES) {
    throw createAppError('FILE_TOO_LARGE', '图片不能超过 5MB', {
      operation,
      status: 413,
      retryable: false
    })
  }
  if (!isAllowedAvatarMime(mime)) {
    throw createAppError('UNSUPPORTED_MEDIA_TYPE', '仅支持 JPEG、PNG、WebP 图片', {
      operation,
      status: 415,
      retryable: false
    })
  }

  if (isAccessNearExpiry(memoryCredentials)) {
    try {
      await refreshSessionCredentials()
    } catch {
      invalidateSessionForAuthFailure()
      throw createAppError('unauthorized', '登录已失效，请重新登录', {
        operation,
        status: 401,
        retryable: false
      })
    }
  }

  const token = memoryCredentials?.accessToken
  if (!token) {
    throw createAppError('unauthorized', '登录已失效，请重新登录', {
      operation,
      status: 401,
      retryable: false
    })
  }

  const config = loadRuntimeConfig()
  const form = new FormData()
  const filename = input.name.trim() || `avatar.${avatarExtension(input.name, mime)}`
  form.append('file', new Blob([new Uint8Array(input.bytes)], { type: mime }), filename)

  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 30_000)
  let response: Response
  try {
    response = await fetch(config.desktopAvatarUploadUrl, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: 'application/json',
        'X-Request-Id': newRequestId()
      },
      body: form,
      signal: controller.signal
    })
  } catch (error) {
    if (error && typeof error === 'object' && 'code' in error) throw error
    throw createAppError('network_error', '网络异常，头像上传失败', {
      operation,
      retryable: true
    })
  } finally {
    clearTimeout(timer)
  }

  const text = await response.text()
  let parsed: unknown = null
  if (text) {
    try {
      parsed = JSON.parse(text)
    } catch {
      throw createAppError('protocol_error', '头像上传响应无法解析', {
        operation,
        status: response.status
      })
    }
  }

  if (response.status === 401 || response.status === 403) {
    invalidateSessionForAuthFailure()
    throw createAppError('unauthorized', '登录已失效，请重新登录', {
      operation,
      status: response.status,
      retryable: false
    })
  }

  if (!response.ok) {
    const err = parseDesktopErrorBody(parsed, `头像上传失败 (HTTP ${response.status})`)
    const rawCode =
      parsed && typeof parsed === 'object' && typeof (parsed as { code?: unknown }).code === 'string'
        ? String((parsed as { code: string }).code)
        : err.code
    if (
      rawCode === 'AUTH_REQUIRED' ||
      rawCode === 'SESSION_EXPIRED' ||
      rawCode === 'SESSION_REVOKED' ||
      err.code === 'unauthorized'
    ) {
      invalidateSessionForAuthFailure()
    }
    throw createAppError(rawCode || err.code, mapAvatarErrorCode(rawCode, err.message), {
      operation,
      status: response.status,
      retryable: err.retryable || response.status >= 500
    })
  }

  const body = (parsed ?? {}) as Record<string, unknown>
  const userId = body.userId != null ? String(body.userId) : ''
  const headUrl = typeof body.headUrl === 'string' ? body.headUrl.trim() : ''
  if (!userId || !headUrl) {
    throw createAppError('protocol_error', '头像上传成功但响应缺少有效 headUrl', {
      operation,
      status: response.status,
      retryable: false
    })
  }

  // Drop late responses after logout / account switch.
  if (expectedGeneration !== sessionGeneration || !memoryCredentials) {
    throw createAppError('stale_session', '会话已变更，已忽略迟到的头像结果', {
      operation,
      retryable: false
    })
  }
  if (expectedUserId && userId !== expectedUserId && userId !== memoryCredentials.userId) {
    throw createAppError('user_mismatch', '头像响应用户与当前登录用户不一致', {
      operation,
      retryable: false
    })
  }
  if (memoryCredentials.userId && userId !== memoryCredentials.userId) {
    throw createAppError('user_mismatch', '头像响应用户与当前登录用户不一致', {
      operation,
      retryable: false
    })
  }

  memoryCredentials = {
    ...memoryCredentials,
    avatarUrl: headUrl,
    userId: memoryCredentials.userId || userId
  }
  ephemeralOnly = !saveCredentials(memoryCredentials)
  sessionGeneration += 1
  emitChanged()

  const user = toSnapshot(memoryCredentials).user
  if (!user) {
    throw createAppError('internal_error', '头像已保存但本地会话异常', { operation })
  }
  return { userId, headUrl, user }
}

/** Test helper: seed an in-memory authenticated session without backend. */
export function __setMemorySessionForTests(credentials: StoredCredentials | null): void {
  memoryCredentials = credentials
  ephemeralOnly = true
  sessionGeneration += 1
  emitChanged()
}

export function createDemoCredentials(account: string): StoredCredentials {
  const deviceId = randomUUID()
  return {
    account,
    accessToken: `memory_${randomUUID()}`,
    refreshToken: `refresh_${randomUUID()}`,
    sessionId: `ds_${randomUUID()}`,
    deviceId,
    userId: `user_${account}`,
    displayName: account
  }
}
