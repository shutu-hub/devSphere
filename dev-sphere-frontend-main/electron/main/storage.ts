import { app, safeStorage } from 'electron'
import {
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  unlinkSync,
  writeFileSync
} from 'node:fs'
import { join } from 'node:path'
import { randomUUID } from 'node:crypto'
import {
  deserializeWindowBounds,
  serializeWindowBounds,
  type SerializedWindowBounds
} from '../../shared/codec'
import { clampUiZoom, UI_ZOOM_DEFAULT } from '../../shared/zoom'
import { logger } from './logger'

export interface RuntimeConfig {
  /** Gateway / shared HTTP root used by legacy IM operation paths. */
  httpBaseUrl: string
  /** New IM HTTP root (no Result envelope), e.g. .../devSphere/im/v1 */
  imBaseUrl: string
  /** Desktop device-session API root, e.g. .../auth/desktop/v1/sessions */
  desktopSessionsBaseUrl: string
  /** Auth user API root, e.g. .../auth/user */
  authUserBaseUrl: string
  /** Captcha image endpoint (legacy web captcha; not required by desktop sessions). */
  captchaBaseUrl: string
  /**
   * Desktop avatar upload (multipart field `file`).
   * Contract: POST /auth/desktop/v1/me/avatar (auth context-path + /desktop/v1/me/avatar).
   */
  desktopAvatarUploadUrl: string
  /** Private IM attachment upload (multipart field `file`). */
  attachmentUploadUrl: string
  wsBaseUrl: string
  ssePath: string
  allowedOrigins: string[]
}

export interface StoredCredentials {
  account: string
  accessToken: string
  refreshToken: string
  sessionId: string
  deviceId: string
  userId: string
  displayName: string
  avatarUrl?: string
  accessExpiresAt?: string
  refreshExpiresAt?: string
}

interface PreferencesFile {
  window?: SerializedWindowBounds
  /** Global UI zoom factor; absent means "never changed by the user". */
  uiZoom?: number
}

const PREFS_FILE = 'desktop-preferences.json'
const CRED_FILE = 'desktop-credentials.bin'
const DEVICE_ID_FILE = 'desktop-device-id.txt'

function userDataPath(...parts: string[]): string {
  const base = app.getPath('userData')
  if (!existsSync(base)) mkdirSync(base, { recursive: true })
  return join(base, ...parts)
}

export function isSafeStorageAvailable(): boolean {
  try {
    return safeStorage.isEncryptionAvailable()
  } catch {
    return false
  }
}

function resolveRuntimeDefaultsPath(): string {
  const candidates = [
    join(app.getAppPath(), 'resources', 'runtime.defaults.json'),
    join(process.resourcesPath, 'runtime.defaults.json'),
    join(process.resourcesPath, 'app.asar.unpacked', 'resources', 'runtime.defaults.json')
  ]
  return candidates.find((path) => existsSync(path)) ?? candidates[0]
}

const FALLBACK_CONFIG: RuntimeConfig = {
  httpBaseUrl: 'http://127.0.0.1:8081',
  imBaseUrl: 'http://127.0.0.1:8081/devSphere/im/v1',
  desktopSessionsBaseUrl: 'http://127.0.0.1:8071/auth/auth/desktop/v1/sessions',
  authUserBaseUrl: 'http://127.0.0.1:8071/auth/user',
  captchaBaseUrl: 'http://127.0.0.1:8071/auth/captcha',
  desktopAvatarUploadUrl: 'http://127.0.0.1:8071/auth/desktop/v1/me/avatar',
  attachmentUploadUrl: 'http://127.0.0.1:8083/oss/oss/im/v1/attachments',
  wsBaseUrl: 'ws://127.0.0.1:9000/ws',
  ssePath: '/devSphere/notice/userConnect',
  allowedOrigins: ['http://127.0.0.1:5175', 'http://localhost:5175']
}

export function loadRuntimeConfig(): RuntimeConfig {
  const defaultsPath = resolveRuntimeDefaultsPath()
  try {
    if (!existsSync(defaultsPath)) return { ...FALLBACK_CONFIG }
    const parsed = JSON.parse(readFileSync(defaultsPath, 'utf8')) as Partial<RuntimeConfig>
    return {
      httpBaseUrl: parsed.httpBaseUrl ?? FALLBACK_CONFIG.httpBaseUrl,
      imBaseUrl: parsed.imBaseUrl ?? FALLBACK_CONFIG.imBaseUrl,
      desktopSessionsBaseUrl:
        parsed.desktopSessionsBaseUrl ?? FALLBACK_CONFIG.desktopSessionsBaseUrl,
      authUserBaseUrl: parsed.authUserBaseUrl ?? FALLBACK_CONFIG.authUserBaseUrl,
      captchaBaseUrl: parsed.captchaBaseUrl ?? FALLBACK_CONFIG.captchaBaseUrl,
      desktopAvatarUploadUrl:
        parsed.desktopAvatarUploadUrl ?? FALLBACK_CONFIG.desktopAvatarUploadUrl,
      attachmentUploadUrl: parsed.attachmentUploadUrl ?? FALLBACK_CONFIG.attachmentUploadUrl,
      wsBaseUrl: parsed.wsBaseUrl ?? FALLBACK_CONFIG.wsBaseUrl,
      ssePath: parsed.ssePath ?? FALLBACK_CONFIG.ssePath,
      allowedOrigins: parsed.allowedOrigins ?? FALLBACK_CONFIG.allowedOrigins
    }
  } catch (error) {
    logger.warn('Failed to load runtime.defaults.json', {
      error: error instanceof Error ? error.message : String(error)
    })
    return { ...FALLBACK_CONFIG }
  }
}

/** Stable per-install device id for desktop session login/refresh. */
export function getOrCreateDeviceId(): string {
  const path = userDataPath(DEVICE_ID_FILE)
  try {
    if (existsSync(path)) {
      const existing = readFileSync(path, 'utf8').trim()
      if (existing) return existing
    }
  } catch {
    // fall through to create
  }
  const deviceId = randomUUID()
  try {
    const temp = `${path}.tmp`
    writeFileSync(temp, deviceId, 'utf8')
    renameSync(temp, path)
  } catch (error) {
    logger.warn('Failed to persist deviceId; using in-memory value for this launch', {
      error: error instanceof Error ? error.message : String(error)
    })
  }
  return deviceId
}

function readPreferences(): PreferencesFile {
  const path = userDataPath(PREFS_FILE)
  if (!existsSync(path)) return {}
  try {
    return JSON.parse(readFileSync(path, 'utf8')) as PreferencesFile
  } catch {
    return {}
  }
}

function writePreferences(prefs: PreferencesFile): void {
  const path = userDataPath(PREFS_FILE)
  const temp = `${path}.tmp`
  writeFileSync(temp, JSON.stringify(prefs, null, 2), 'utf8')
  renameSync(temp, path)
}

export function loadWindowBounds(): SerializedWindowBounds | null {
  return deserializeWindowBounds(readPreferences().window)
}

export function saveWindowBounds(bounds: SerializedWindowBounds): void {
  const prefs = readPreferences()
  prefs.window = serializeWindowBounds(bounds)
  writePreferences(prefs)
}

/** Persisted global UI zoom factor (defaults to {@link UI_ZOOM_DEFAULT}). */
export function loadUiZoom(): number {
  return clampUiZoom(readPreferences().uiZoom ?? UI_ZOOM_DEFAULT)
}

export function saveUiZoom(factor: number): void {
  try {
    const prefs = readPreferences()
    prefs.uiZoom = clampUiZoom(factor)
    writePreferences(prefs)
  } catch (error) {
    logger.warn('Failed to persist UI zoom', {
      error: error instanceof Error ? error.message : String(error)
    })
  }
}

export function saveCredentials(credentials: StoredCredentials): boolean {
  if (!isSafeStorageAvailable()) {
    logger.warn('safeStorage unavailable; credentials will not be persisted')
    return false
  }
  try {
    const encrypted = safeStorage.encryptString(JSON.stringify(credentials))
    const path = userDataPath(CRED_FILE)
    const temp = `${path}.tmp`
    writeFileSync(temp, encrypted)
    renameSync(temp, path)
    return true
  } catch (error) {
    logger.warn('safeStorage encryption failed; credentials will not be persisted', {
      error: error instanceof Error ? error.message : String(error)
    })
    return false
  }
}

export function loadCredentials(): StoredCredentials | null {
  if (!isSafeStorageAvailable()) return null
  const path = userDataPath(CRED_FILE)
  if (!existsSync(path)) return null
  try {
    const decrypted = safeStorage.decryptString(readFileSync(path))
    const parsed = JSON.parse(decrypted) as Partial<StoredCredentials>
    if (
      !parsed.accessToken ||
      !parsed.refreshToken ||
      !parsed.userId ||
      !parsed.sessionId ||
      !parsed.deviceId
    ) {
      logger.warn('Stored credentials missing desktop session fields; clearing')
      clearCredentials()
      return null
    }
    return parsed as StoredCredentials
  } catch (error) {
    logger.warn('Failed to decrypt stored credentials', {
      error: error instanceof Error ? error.message : String(error)
    })
    return null
  }
}

export function clearCredentials(): void {
  const path = userDataPath(CRED_FILE)
  if (!existsSync(path)) return
  try {
    unlinkSync(path)
  } catch (error) {
    logger.warn('Failed to clear credentials file', {
      error: error instanceof Error ? error.message : String(error)
    })
  }
}
