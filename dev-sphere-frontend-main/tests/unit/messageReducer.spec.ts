import { describe, expect, it } from 'vitest'
import {
  createEmptyMessageIndexes,
  listRoomMessages,
  messageReducer
} from '../../src/features/im/messageReducer'
import type { Message } from '../../src/features/im/types'

function baseMessage(patch: Partial<Message> = {}): Message {
  return {
    localKey: 'local_1',
    clientMessageId: 'client_1',
    roomId: 'room_1',
    senderId: 'user_1',
    content: { kind: 'text', text: 'hello' },
    state: 'queued',
    createdAt: 1000,
    ...patch
  }
}

describe('messageReducer', () => {
  it('advances queued → sending → accepted → sent', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, { type: 'enqueue', message: baseMessage() })
    state = messageReducer(state, { type: 'mark-sending', localKey: 'local_1' })
    expect(state.byLocalKey.local_1?.state).toBe('sending')

    state = messageReducer(state, {
      type: 'ack',
      clientMessageId: 'client_1',
      serverMsgId: 'srv_temp'
    })
    expect(state.byLocalKey.local_1?.state).toBe('accepted')

    state = messageReducer(state, {
      type: 'final',
      message: baseMessage({
        localKey: 'srv_9',
        serverId: '9',
        clientMessageId: 'client_1',
        state: 'sent'
      })
    })
    expect(state.byLocalKey.local_1?.state).toBe('sent')
    expect(state.byLocalKey.local_1?.serverId).toBe('9')
  })

  it('does not degrade sent when late ACK arrives', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, {
      type: 'enqueue',
      message: baseMessage({ state: 'sent', serverId: '9' })
    })
    state = messageReducer(state, {
      type: 'ack',
      clientMessageId: 'client_1',
      serverMsgId: 'other'
    })
    expect(state.byLocalKey.local_1?.state).toBe('sent')
  })

  it('handles final-before-ack ordering', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, {
      type: 'enqueue',
      message: baseMessage({ state: 'sending' })
    })
    state = messageReducer(state, {
      type: 'final',
      message: baseMessage({
        localKey: 'incoming',
        serverId: '99',
        clientMessageId: 'client_1',
        state: 'sent'
      })
    })
    expect(state.byLocalKey.local_1?.state).toBe('sent')

    state = messageReducer(state, {
      type: 'ack',
      clientMessageId: 'client_1',
      serverMsgId: 'ack_only'
    })
    expect(state.byLocalKey.local_1?.state).toBe('sent')
  })

  it('marks ERROR and supports retry without changing clientMessageId index', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, {
      type: 'enqueue',
      message: baseMessage({ state: 'sending' })
    })
    state = messageReducer(state, {
      type: 'error',
      clientMessageId: 'client_1',
      error: { code: 'server_reject', message: 'denied', retryable: true }
    })
    expect(state.byLocalKey.local_1?.state).toBe('failed')

    state = messageReducer(state, { type: 'retry', localKey: 'local_1' })
    expect(state.byLocalKey.local_1?.state).toBe('queued')
    expect(state.byClientId.client_1).toBe('local_1')
  })

  it('ack timeout becomes unknown and does not touch accepted', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, {
      type: 'enqueue',
      message: baseMessage({ state: 'sending' })
    })
    state = messageReducer(state, { type: 'ack-timeout', clientMessageId: 'client_1' })
    expect(state.byLocalKey.local_1?.state).toBe('unknown')

    state = messageReducer(state, {
      type: 'ack',
      clientMessageId: 'client_1'
    })
    state = messageReducer(state, { type: 'ack-timeout', clientMessageId: 'client_1' })
    expect(state.byLocalKey.local_1?.state).toBe('accepted')
  })

  it('merges history duplicates by serverId/clientMessageId', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, {
      type: 'enqueue',
      message: baseMessage({
        state: 'sent',
        serverId: '100',
        clientMessageId: 'c100'
      })
    })
    state = messageReducer(state, {
      type: 'history-merge',
      roomId: 'room_1',
      prepend: true,
      messages: [
        baseMessage({
          localKey: 'hist_100',
          serverId: '100',
          clientMessageId: 'c100',
          content: { kind: 'text', text: 'from history' },
          state: 'sent'
        })
      ]
    })
    const list = listRoomMessages(state, 'room_1')
    expect(list).toHaveLength(1)
    expect(list[0]?.content).toEqual({ kind: 'text', text: 'from history' })
  })

  it('recall keeps localKey and replaces content', () => {
    let state = createEmptyMessageIndexes()
    state = messageReducer(state, {
      type: 'enqueue',
      message: baseMessage({ state: 'sent', serverId: '77' })
    })
    state = messageReducer(state, {
      type: 'recall',
      serverId: '77',
      placeholder: '消息已撤回'
    })
    expect(state.byLocalKey.local_1?.localKey).toBe('local_1')
    expect(state.byLocalKey.local_1?.content).toEqual({
      kind: 'recalled',
      text: '消息已撤回'
    })
  })
})
