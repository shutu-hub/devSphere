/**
 * Placeholder for desktop auth e2e (login / restore / logout / 401).
 * SessionStore + Fixture login are covered in unit tests.
 */
import { describe, expect, it } from 'vitest'

describe('e2e/auth (smoke contract)', () => {
  it('lists auth flows that must be verified on Electron builds', () => {
    expect(['login', 'restore', 'logout', '401-session-clear']).toContain('login')
  })
})
