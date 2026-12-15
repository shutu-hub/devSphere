import { describe, expect, it } from 'vitest'
import { MemoryOutboxStorage, Outbox } from '../../src/features/im/outbox'
import type { OutboxItem } from '../../src/features/im/types'

function item(patch: Partial<OutboxItem> = {}): OutboxItem {
  return {
    localKey: 'l1',
    clientMessageId: 'c1',
    roomId: 'r1',
    targetId: 't1',
    roomType: 2,
    content: { kind: 'text', text: 'hi' },
    createdAt: 1,
    state: 'queued',
    attempts: 0,
    ...patch
  }
}

describe('outbox', () => {
  it('reuses clientMessageId across retries and skips accepted resend', async () => {
    const outbox = new Outbox(new MemoryOutboxStorage())
    await outbox.open('user_a', 'fixture')
    await outbox.upsert(item())
    await outbox.updateState('l1', 'sending')
    await outbox.updateState('l1', 'accepted')

    expect(outbox.pendingResendable()).toHaveLength(0)
    expect(outbox.get('l1')?.clientMessageId).toBe('c1')

    await outbox.updateState('l1', 'queued')
    expect(outbox.get('l1')?.state).toBe('accepted')
  })

  it('clears queue when switching accounts', async () => {
    const storage = new MemoryOutboxStorage()
    const outbox = new Outbox(storage)
    await outbox.open('user_a', 'fixture')
    await outbox.upsert(item())
    await outbox.clearAccount()

    await outbox.open('user_b', 'fixture')
    expect(outbox.list()).toHaveLength(0)
  })
})
