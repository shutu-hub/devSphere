import { describe, expect, it } from 'vitest'
import {
  buildMessageActionItems,
  canRecallMessage,
  MESSAGE_ACTION_COPY,
  RECALL_WINDOW_MS
} from '../../src/features/im/messageActions'
import type { Message } from '../../src/features/im/types'

function baseMessage(overrides: Partial<Message> = {}): Message {
  return {
    localKey: 'm1',
    serverId: 's1',
    roomId: 'r1',
    senderId: 'me',
    content: { kind: 'text', text: 'hello' },
    state: 'sent',
    createdAt: Date.now(),
    ...overrides
  }
}

describe('messageActions', () => {
  it('allows recall only for own recent messages', () => {
    const now = Date.now()
    expect(canRecallMessage(baseMessage({ createdAt: now }), 'me', now)).toBe(true)
    expect(canRecallMessage(baseMessage({ createdAt: now }), 'other', now)).toBe(false)
    expect(
      canRecallMessage(
        baseMessage({ createdAt: now - RECALL_WINDOW_MS - 1 }),
        'me',
        now
      )
    ).toBe(false)
  })

  it('hides recall for peer messages and shows it for self', () => {
    const selfItems = buildMessageActionItems(baseMessage(), 'me')
    const peerItems = buildMessageActionItems(
      baseMessage({ senderId: 'other' }),
      'me'
    )
    expect(selfItems.some((i) => i.id === 'recall' && !i.disabled)).toBe(true)
    expect(peerItems.some((i) => i.id === 'recall')).toBe(false)
  })

  it('disables recall when expired and keeps placeholder for recalled', () => {
    const now = Date.now()
    const expired = buildMessageActionItems(
      baseMessage({ createdAt: now - RECALL_WINDOW_MS - 5_000 }),
      'me',
      now
    )
    const recall = expired.find((i) => i.id === 'recall')
    expect(recall?.disabled).toBe(true)
    expect(recall?.disabledReason).toBe(MESSAGE_ACTION_COPY.recallExpired)

    const recalled = buildMessageActionItems(
      baseMessage({ content: { kind: 'recalled', text: MESSAGE_ACTION_COPY.recalledPlaceholder } }),
      'me',
      now
    )
    expect(recalled.every((i) => i.id !== 'recall' && i.id !== 'delete')).toBe(true)
  })
})
