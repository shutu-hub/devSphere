import { defineStore } from 'pinia'
import { ref } from 'vue'
import type { AppError, LoginInput, SessionSnapshot } from '../../shared/contracts'
import { getPlatform } from '../platform'

export const useSessionStore = defineStore('desktop-session', () => {
  const snapshot = ref<SessionSnapshot>({
    status: 'anonymous',
    user: null,
    sessionId: null,
    restoredAt: null,
    ephemeralOnly: false,
    source: 'web'
  })
  const ready = ref(false)
  const busy = ref(false)
  const error = ref<AppError | null>(null)
  const generation = ref(0)
  let stopWatch: (() => void) | null = null

  function applySnapshot(next: SessionSnapshot, expectedGeneration?: number): void {
    if (expectedGeneration != null && expectedGeneration !== generation.value) return
    snapshot.value = next
  }

  function ensureWatch(): void {
    if (stopWatch) return
    // Platform pushes are source of truth; do not bind to a stale generation.
    stopWatch = getPlatform().session.onChanged((value) => {
      snapshot.value = value
    })
  }

  async function restore(): Promise<SessionSnapshot> {
    busy.value = true
    error.value = null
    generation.value += 1
    const current = generation.value
    try {
      ensureWatch()
      const next = await getPlatform().session.restore()
      applySnapshot(next, current)
      ready.value = true
      return next
    } catch (err) {
      error.value = normalizeError(err, 'session.restore')
      ready.value = true
      throw error.value
    } finally {
      busy.value = false
    }
  }

  async function login(input: LoginInput): Promise<SessionSnapshot> {
    busy.value = true
    error.value = null
    generation.value += 1
    const current = generation.value
    try {
      ensureWatch()
      const next = await getPlatform().session.login(input)
      applySnapshot(next, current)
      return next
    } catch (err) {
      error.value = normalizeError(err, 'session.login')
      throw error.value
    } finally {
      busy.value = false
    }
  }

  async function logout(): Promise<void> {
    busy.value = true
    error.value = null
    generation.value += 1
    const current = generation.value
    try {
      ensureWatch()
      await getPlatform().session.logout()
      applySnapshot(
        {
          status: 'anonymous',
          user: null,
          sessionId: null,
          restoredAt: Date.now(),
          ephemeralOnly: false,
          source: getPlatform().kind
        },
        current
      )
    } catch (err) {
      error.value = normalizeError(err, 'session.logout')
      throw error.value
    } finally {
      busy.value = false
    }
  }

  function dispose(): void {
    stopWatch?.()
    stopWatch = null
  }

  return {
    snapshot,
    ready,
    busy,
    error,
    generation,
    restore,
    login,
    logout,
    dispose
  }
})

function extractAppErrorPayload(text: string): AppError | null {
  try {
    const direct = JSON.parse(text) as AppError
    if (direct?.code && direct?.message) return direct
  } catch {
    // fall through
  }
  const match = text.match(/\{[\s\S]*\}/)
  if (!match) return null
  try {
    const nested = JSON.parse(match[0]) as AppError
    if (nested?.code && nested?.message) return nested
  } catch {
    return null
  }
  return null
}

function normalizeError(err: unknown, operation: string): AppError {
  if (err && typeof err === 'object' && 'code' in err && 'message' in err) {
    const value = err as AppError
    // Electron may wrap JSON into message; prefer nested payload when present.
    const nested = typeof value.message === 'string' ? extractAppErrorPayload(value.message) : null
    return nested
      ? { ...nested, operation: nested.operation ?? operation }
      : { ...value, operation: value.operation ?? operation }
  }
  if (err instanceof Error) {
    const parsed = extractAppErrorPayload(err.message)
    if (parsed) {
      return { ...parsed, operation: parsed.operation ?? operation }
    }
    return {
      code: 'internal_error',
      message: err.message,
      retryable: false,
      operation
    }
  }
  return {
    code: 'internal_error',
    message: String(err),
    retryable: false,
    operation
  }
}
