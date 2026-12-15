import { describe, expect, it } from 'vitest'
import {
  decodeMessageContent,
  encodeCodeContent,
  encodeFileContent,
  parseJsonProtectingIds,
  toIdString
} from '../../shared/codec'
import { MessageContentType } from '../../shared/protocol'

describe('codec', () => {
  it('stringizes safe integer ids', () => {
    expect(toIdString(42)).toBe('42')
    expect(toIdString('42')).toBe('42')
  })

  it('protects unsafe integers in JSON', () => {
    const raw = '{"id":9007199254740993,"name":"x"}'
    const parsed = parseJsonProtectingIds(raw) as { id: string; name: string }
    expect(parsed.id).toBe('9007199254740993')
    expect(parsed.name).toBe('x')
  })

  it('decodes code fences as code content', () => {
    const encoded = encodeCodeContent('const a = 1', 'typescript')
    expect(decodeMessageContent(MessageContentType.TEXT, encoded)).toEqual({
      kind: 'code',
      language: 'typescript',
      code: 'const a = 1'
    })
  })

  it('decodes file v1 and legacy url', () => {
    const v1 = encodeFileContent({
      v: 1,
      kind: 'file',
      url: 'https://cdn/x.pdf',
      name: 'x.pdf',
      size: 10,
      mime: 'application/pdf'
    })
    expect(decodeMessageContent(MessageContentType.FILE, v1)).toMatchObject({
      kind: 'file',
      name: 'x.pdf',
      url: 'https://cdn/x.pdf'
    })
    expect(
      decodeMessageContent(MessageContentType.FILE, 'https://cdn/old.bin')
    ).toMatchObject({ kind: 'file', url: 'https://cdn/old.bin' })
  })

  it('decodes server call record cards (types 8/9)', () => {
    expect(
      decodeMessageContent(MessageContentType.VOICE_CALL, 'DURATION:00:20')
    ).toEqual({ kind: 'call-record', summary: 'DURATION:00:20', media: 'audio' })
    expect(
      decodeMessageContent(MessageContentType.VIDEO_CALL, 'MISSED')
    ).toEqual({ kind: 'call-record', summary: 'MISSED', media: 'video' })
  })

  it('falls back to call-record for legacy TEXT tokens', () => {
    expect(decodeMessageContent(MessageContentType.TEXT, 'CANCELLED')).toEqual({
      kind: 'call-record',
      summary: 'CANCELLED'
    })
    expect(decodeMessageContent(MessageContentType.TEXT, 'DURATION:01:02:03')).toEqual({
      kind: 'call-record',
      summary: 'DURATION:01:02:03'
    })
  })

  it('keeps unknown types as unsupported', () => {
    expect(decodeMessageContent(99, 'payload')).toEqual({
      kind: 'unsupported',
      rawType: 99,
      summary: 'payload'
    })
  })
})
