import type { LoginInput, RegisterInput, RegisterResult, SessionSnapshot } from '../../shared/contracts'
import { createAppError } from '../../shared/contracts'
import { getPlatform } from '../platform'
import { useSessionStore } from '../stores/sessionStore'

/**
 * Desktop session orchestration. Does not replace web `authService.ts`.
 * Tokens never enter this layer.
 */
export async function restoreDesktopSession(): Promise<SessionSnapshot> {
  return useSessionStore().restore()
}

export async function loginDesktopSession(input: LoginInput): Promise<SessionSnapshot> {
  return useSessionStore().login(input)
}

export async function logoutDesktopSession(): Promise<void> {
  await useSessionStore().logout()
}

/** Creates an ordinary account. Does not authenticate or store credentials. */
export async function registerDesktopAccount(input: RegisterInput): Promise<RegisterResult> {
  const register = getPlatform().session.register
  if (!register) {
    throw createAppError('unsupported', '当前平台不支持注册', {
      operation: 'session.register',
      retryable: false
    })
  }
  return register(input)
}
