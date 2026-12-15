import { describe, expect, it } from 'vitest'
import { ChatClient } from '../../src/features/im/chatClient'
import { MemoryOutboxStorage, Outbox } from '../../src/features/im/outbox'

describe('chatClient', () => {
  it('creates a single clientMessageId per enqueue and keeps it on retry', async () => {
    const client = new ChatClient({
      outbox: new Outbox(new MemoryOutboxStorage()),
      ackTimeoutMs: 50
    })
    await client.bindAccount('u1', 'fixture')
    const message = await client.enqueueAndSend({
      roomId: 'r1',
      targetId: 'u2',
      roomType: 2,
      content: { kind: 'text', text: 'hi' },
      selfId: 'u1'
    })
    expect(message.clientMessageId).toBeTruthy()
    const firstId = message.clientMessageId!

    await client.outbox.updateState(message.localKey, 'failed', {
      code: 'x',
      message: 'fail',
      retryable: true
    })
    const retried = await client.retry(message.localKey)
    expect(retried?.clientMessageId).toBe(firstId)
  })
})
