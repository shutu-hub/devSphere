import { describe, expect, it } from 'vitest'
import {
  contentToWireType,
  decodeMessageContent,
  encodeOutboundContent,
  encodeRichContent,
  type RichMessagePayloadV1
} from '../../shared/codec'
import { MessageContentType } from '../../shared/protocol'

const payload: RichMessagePayloadV1 = {
  v: 1,
  kind: 'rich',
  text: '看下这两张图',
  attachments: [
    {
      key: 'a1',
      kind: 'image',
      url: 'https://cdn.example/a.png',
      name: 'a.png',
      size: 1200,
      mime: 'image/png',
      attachmentId: 'att_a'
    },
    {
      key: 'a2',
      kind: 'file',
      url: '',
      name: 'spec.pdf',
      size: 2048,
      mime: 'application/pdf',
      attachmentId: 'att_b',
      sha256: 'sha'
    }
  ]
}

describe('rich message codec', () => {
  it('decodes a rich TEXT envelope', () => {
    const decoded = decodeMessageContent(MessageContentType.TEXT, encodeRichContent(payload))
    expect(decoded).toEqual({
      kind: 'rich',
      text: '看下这两张图',
      attachments: payload.attachments
    })
  })

  it('maps rich to TEXT and round-trips through outbound encoding', () => {
    const content = decodeMessageContent(MessageContentType.TEXT, encodeRichContent(payload))
    expect(contentToWireType(content)).toBe(MessageContentType.TEXT)
    const encoded = encodeOutboundContent(content)
    expect(decodeMessageContent(MessageContentType.TEXT, encoded)).toEqual(content)
  })

  it('drops attachments without url or attachmentId', () => {
    const decoded = decodeMessageContent(
      MessageContentType.TEXT,
      JSON.stringify({
        v: 1,
        kind: 'rich',
        text: '',
        attachments: [
          { key: 'x', kind: 'image', name: 'orphan.png' },
          { key: 'y', kind: 'video', url: 'https://x/v.mp4' }
        ]
      })
    )
    expect(decoded.kind).toBe('text')
  })

  it('accepts app-served sticker paths as image content', () => {
    const decoded = decodeMessageContent(
      MessageContentType.IMAGE,
      '/design-assets/stickers/smile.svg'
    )
    expect(decoded).toMatchObject({
      kind: 'image',
      url: '/design-assets/stickers/smile.svg'
    })
  })
})
