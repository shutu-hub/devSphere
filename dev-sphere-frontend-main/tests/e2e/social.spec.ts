import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { createFixtureAdapter } from '../../src/platform/fixture'
import { resetPlatformForTests, setPlatformForTests } from '../../src/platform'
import { mapPathToShellVariant } from '../../src/router/desktop'
import { useExperienceStore } from '../../src/stores/experienceStore'
import { useSocialStore } from '../../src/stores/socialStore'
import * as socialService from '../../src/services/socialService'
import {
  FIXTURE_DISCOVERY_PEOPLE,
  resetSocialFixtures,
  resolveHostReply
} from '../../src/features/social/fixtureData'

describe('e2e/social routes', () => {
  it('maps discovery profile host and experience routes', () => {
    expect(mapPathToShellVariant('/discover')).toBe('discovery-v9')
    expect(mapPathToShellVariant('/people/10002')).toBe('profile-v7')
    expect(mapPathToShellVariant('/people/10002/host')).toBe('host-v7')
    expect(mapPathToShellVariant('/experiences/exp-weekend-photo')).toBe('experience-v6')
  })
})

describe('e2e/social real fixture flows', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    setPlatformForTests(createFixtureAdapter())
    resetSocialFixtures()
  })

  it('discover → public profile → host keeps per-user replies', async () => {
    const social = useSocialStore()
    await social.loadDiscover()
    expect(social.people.length).toBe(FIXTURE_DISCOVERY_PEOPLE.length)

    await social.loadProfile('10002')
    expect(social.profile?.userId).toBe('10002')
    expect(social.profile?.name).toBe('林予')

    social.beginHost('10002', '林予')
    await social.askHost('10002', '为什么开始摄影？')
    // Skip the seeded welcome bubble; assert the latest host reply.
    const linHost = [...social.hostMessages].reverse().find((m) => m.role === 'host' && !m.pending)
    expect(linHost?.text).toContain('下班路上')
    expect(linHost?.text).not.toContain('陈默')

    social.leaveHost()
    social.beginHost('10003', '陈默')
    await social.askHost('10003', '为什么开始摄影？')
    const chenHost = [...social.hostMessages].reverse().find((m) => m.role === 'host' && !m.pending)
    expect(chenHost?.text).toContain('陈默')
    expect(chenHost?.text).not.toContain('下班路上')

    const isolated = resolveHostReply('10002', '摄影')
    expect(isolated?.text).toContain('下班路上')
    const other = await socialService.hostChat('10004', '摄影')
    expect(other.status).toBe('unavailable')
  })

  it('contact person requires a friend roomId from contacts', async () => {
    const social = useSocialStore()
    // Fixture friends include 林予 with roomId 20003
    const roomId = await social.tryContact('10002')
    expect(roomId).toBe('20003')

    const denied = await socialService.contactPerson('99999')
    expect(denied.status).toBe('unavailable')
    expect(denied.status === 'unavailable' ? denied.reason : '').toMatch(/好友|联系|无效/)
  })

  it('experience both-joined gate and continue-chat only after chat stage', async () => {
    const experience = useExperienceStore()
    await experience.load('exp-one-sided')
    expect(experience.record?.bothJoined).toBe(false)
    await experience.advance('story')
    expect(experience.record?.stage).toBe('photo')
    expect(experience.error).toMatch(/双方/)

    await experience.load('exp-weekend-photo')
    expect(experience.record?.stage).toBe('story')
    expect(experience.record?.bothJoined).toBe(true)

    const early = await experience.continuePrivateChat()
    expect(early).toBeNull()
    expect(experience.error).toMatch(/尚未结束|聊彼此/)

    await experience.advance('chat')
    expect(experience.record?.stage).toBe('chat')

    // After chat stage, continue uses contacts.list roomId (fixture: 20003)
    const after = await experience.continuePrivateChat()
    expect(after).toBe('20003')
  })

  it('deep-link shell variants stay stable after refresh-style remount', async () => {
    const social = useSocialStore()
    await social.loadProfile('10002')
    expect(mapPathToShellVariant('/people/10002')).toBe('profile-v7')
    social.leaveProfile()
    await social.loadProfile('10002')
    expect(social.profile?.userId).toBe('10002')
    expect(mapPathToShellVariant('/people/10002/host')).toBe('host-v7')
    expect(mapPathToShellVariant('/experiences/exp-weekend-photo')).toBe('experience-v6')
  })
})
