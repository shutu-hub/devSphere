import { afterEach, describe, expect, it } from 'vitest'
import { accountDb } from '../../src/db'
import {
  clearRichContentForRoom,
  hydrateRichContent,
  rememberRichContent
} from '../../src/features/im/richContentCache'
import type { Message, MessageContent } from '../../src/features/im/types'

const rich: MessageContent = {
  kind: 'rich',
  text: '两张图',
  attachments: [
    {
      key: 'a',
      kind: 'image',
      url: 'https://cdn/x.png',
      name: 'x.png',
      attachmentId: 'att_x'
    },
    {
      key: 'b',
      kind: 'file',
      url: '',
      name: 'y.pdf',
      attachmentId: 'att_y',
      size: 10
    }
  ]
}

function message(patch: Partial<Message> = {}): Message {
  return {
    localKey: 'local_1',
    clientMessageId: 'client_1',
    serverId: 'server_1',
    roomId: '20001',
    senderId: '1',
    content: { kind: 'text', text: '两张图' },
    state: 'sent',
    createdAt: Date.now(),
    ...patch
  }
}

afterEach(() => {
  accountDb.close()
})

describe('richContentCache', () => {
  it('restores rich attachments by client or server id', () => {
    accountDb.open({ env: 'test', serviceOrigin: 'unit', accountId: 'rich-1' })
    rememberRichContent({
      roomId: '20001',
      clientMessageId: 'client_1',
      content: rich
    })
    rememberRichContent({
      roomId: '20001',
      serverId: 'server_1',
      clientMessageId: 'client_1',
      content: rich
    })

    expect(hydrateRichContent(message()).content).toMatchObject({ kind: 'rich' })
    expect(
      hydrateRichContent(message({ clientMessageId: 'client_1', serverId: undefined })).content
    ).toMatchObject({ kind: 'rich' })
  })

  it('does not hydrate a different room and can clear by room', () => {
    accountDb.open({ env: 'test', serviceOrigin: 'unit', accountId: 'rich-2' })
    rememberRichContent({ roomId: '20001', serverId: 'server_1', content: rich })
    expect(hydrateRichContent(message({ roomId: '20002' })).content.kind).toBe('text')

    clearRichContentForRoom('20001')
    expect(hydrateRichContent(message()).content.kind).toBe('text')
  })
})
