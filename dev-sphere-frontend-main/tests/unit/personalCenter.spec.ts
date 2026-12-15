import { describe, expect, it } from 'vitest'
import {
  buildPersonalCenterProfile,
  computeCompletion,
  sectionFromRoute
} from '../../src/features/settings/personalCenter'

describe('personalCenter', () => {
  it('maps route sections', () => {
    expect(sectionFromRoute(undefined)).toBe('overview')
    expect(sectionFromRoute('profile')).toBe('profile')
    expect(sectionFromRoute('security')).toBe('security')
    expect(sectionFromRoute('notifications')).toBe('notifications')
    expect(sectionFromRoute('unknown')).toBe('overview')
  })

  it('builds fixture-friendly profile with sample fallbacks', () => {
    const profile = buildPersonalCenterProfile(
      { id: '10001', displayName: '林予' },
      {},
      { useSampleFallbacks: true }
    )
    expect(profile.username).toBe('linyu')
    expect(profile.tags).toContain('摄影')
    expect(profile.completion).toBeGreaterThan(50)
  })

  it('computes completion from available fields', () => {
    expect(computeCompletion({})).toBe(0)
    expect(
      computeCompletion({
        displayName: '林予',
        avatarUrl: 'x',
        bio: 'bio',
        tags: ['a']
      })
    ).toBe(100)
  })
})
