import { describe, expect, it } from 'vitest'
import { mapPathToShellVariant } from '../../src/router/desktop'

describe('shell variant route mapping', () => {
  it('maps nine-page routes to expected variants', () => {
    expect(mapPathToShellVariant('/chat')).toBe('im-v5')
    expect(mapPathToShellVariant('/contacts')).toBe('contacts-v1')
    expect(mapPathToShellVariant('/discover')).toBe('discovery-v9')
    expect(mapPathToShellVariant('/people/u1')).toBe('profile-v7')
    expect(mapPathToShellVariant('/people/u1/host')).toBe('host-v7')
    expect(mapPathToShellVariant('/experiences/e1')).toBe('experience-v6')
    expect(mapPathToShellVariant('/agent')).toBe('agent-v13')
    expect(mapPathToShellVariant('/agent/t1/schedule/a1')).toBe('schedule-v14')
    expect(mapPathToShellVariant('/activities')).toBe('activity-v10')
    expect(mapPathToShellVariant('/activities/a1')).toBe('activity-v10')
  })
})
