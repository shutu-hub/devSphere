import {
  createAppError,
  type ApiInputMap,
  type ApiOperation,
  type ApiOutputMap,
  type LoginInput,
  type LogoutResult,
  type RegisterInput,
  type RegisterResult,
  type RuntimeInfo,
  type SessionSnapshot,
  type WindowState
} from '../../shared/contracts'
import { unsupportedOperationError } from '../../shared/operations'
import type { PlatformAdapter } from './types'

const anonymous: SessionSnapshot = {
  status: 'anonymous',
  user: null,
  sessionId: null,
  restoredAt: null,
  ephemeralOnly: false,
  source: 'web'
}

let snapshot: SessionSnapshot = { ...anonymous }
const sessionListeners = new Set<(value: SessionSnapshot) => void>()

function emitSession(): void {
  for (const listener of sessionListeners) listener(snapshot)
}

export function createWebAdapter(): PlatformAdapter {
  return {
    kind: 'web',
    async getRuntimeInfo(): Promise<RuntimeInfo> {
      return {
        platform: 'web',
        appName: 'DevSphere',
        versions: {},
        connectionStatus: 'unsupported',
        safeStorageAvailable: false
      }
    },
    window: {
      async minimize(): Promise<void> {
        throw createAppError('unsupported', 'Window controls are unavailable in browser preview')
      },
      async toggleMaximize(): Promise<void> {
        throw createAppError('unsupported', 'Window controls are unavailable in browser preview')
      },
      async close(): Promise<void> {
        throw createAppError('unsupported', 'Window controls are unavailable in browser preview')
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
        snapshot = {
          ...anonymous,
          restoredAt: Date.now()
        }
        emitSession()
        return snapshot
      },
      async login(_input: LoginInput): Promise<SessionSnapshot> {
        throw createAppError(
          'unavailable',
          '浏览器预览无凭证桥。请使用 Fixture 模式预览登录，或在 Electron 中连接真实后端。',
          { operation: 'session.login', retryable: false }
        )
      },
      async logout(): Promise<LogoutResult> {
        snapshot = {
          ...anonymous,
          restoredAt: Date.now()
        }
        emitSession()
        return { ok: true }
      },
      async register(_input: RegisterInput): Promise<RegisterResult> {
        throw createAppError(
          'unavailable',
          '浏览器预览不支持注册。请使用 Fixture 或 Electron。',
          { operation: 'session.register', retryable: false }
        )
      },
      onChanged(listener: (value: SessionSnapshot) => void): () => void {
        sessionListeners.add(listener)
        return () => sessionListeners.delete(listener)
      }
    },
    api: {
      async invoke<K extends ApiOperation>(
        operation: K,
        _input: ApiInputMap[K]
      ): Promise<ApiOutputMap[K]> {
        throw unsupportedOperationError(operation)
      }
    }
  }
}
