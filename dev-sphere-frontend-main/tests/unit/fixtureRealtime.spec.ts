import { describe, expect, it } from 'vitest'
import { createFixtureAdapter } from '../../src/platform/fixture'

describe('fixture realtime', () => {
  it('emits ACK then final chat for sendChat', async () => {
    const platform = createFixtureAdapter()
    await platform.session.login({ account: 'demo', password: 'x' })

    const events: string[] = []
    const stop = platform.realtime!.onEvent((event) => {
      events.push(event.kind)
    })

    await platform.realtime!.start()
    await platform.realtime!.sendChat({
      targetId: '20001',
      roomType: 1,
      content: 'ping',
      tempId: 'temp-1',
      messageType: 1
    })

    expect(events).toContain('connection')
    expect(events).toContain('ack')
    expect(events).toContain('chat')
    stop()
  })

  it('lists fixture conversations without claiming real backend', async () => {
    const platform = createFixtureAdapter()
    const page = await platform.api.invoke('rooms.list', { page: 1, limit: 50 })
    expect(page.records.length).toBeGreaterThan(0)
    expect(page.records[0]?.roomName).toBe('前端开发组')
  })
})
