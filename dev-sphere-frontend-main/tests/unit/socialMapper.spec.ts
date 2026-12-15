import { describe, expect, it } from 'vitest'
import { assertNoPrivateFields, asUserId, pickPublicProfile } from '../../src/features/social/mappers'
import { FIXTURE_PUBLIC_PROFILES } from '../../tests/fixtures/social-data'

describe('social mapper', () => {
  it('keeps string ids and drops unknown private fields', () => {
    expect(asUserId(10002)).toBe('10002')
    expect(asUserId('10002')).toBe('10002')
    const raw = {
      ...FIXTURE_PUBLIC_PROFILES['10002'],
      calendar: 'secret',
      agentMemory: 'no'
    } as Record<string, unknown>
    raw.userId = 10002
    expect(assertNoPrivateFields(raw)).toEqual(['calendar', 'agentMemory'])
    const profile = pickPublicProfile(raw, '10001')
    expect(profile?.userId).toBe('10002')
    expect(profile?.isSelf).toBe(false)
    expect(profile && 'calendar' in profile).toBe(false)
  })

  it('marks self profile by session id', () => {
    const profile = pickPublicProfile(
      { ...FIXTURE_PUBLIC_PROFILES['10001'] } as Record<string, unknown>,
      '10001'
    )
    expect(profile?.isSelf).toBe(true)
  })
})
