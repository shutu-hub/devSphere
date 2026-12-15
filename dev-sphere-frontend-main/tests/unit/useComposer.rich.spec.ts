import { describe, expect, it } from 'vitest'
import { ref } from 'vue'
import { useComposer, type ComposerAttachment } from '../../src/features/im/useComposer'
import type { MessageContent } from '../../src/features/im/types'

function attachment(
  token: string,
  mime: string,
  patch: Partial<ComposerAttachment> = {}
): ComposerAttachment {
  return {
    token,
    name: token,
    size: 100,
    mime,
    status: 'uploaded',
    progress: 100,
    url: `https://cdn.example/${token}`,
    attachmentId: `att_${token}`,
    ...patch
  }
}

function create(sent: MessageContent[]) {
  return useComposer({
    sendKey: ref<'enter' | 'ctrlEnter'>('enter'),
    onSend: async ({ content }) => {
      sent.push(content)
      return true
    }
  })
}

describe('useComposer rich payloads', () => {
  it('keeps a single image without text as an image message', async () => {
    const sent: MessageContent[] = []
    const composer = create(sent)
    composer.addAttachment(attachment('a', 'image/png'))
    expect(await composer.submit()).toBe(true)
    expect(sent[0]).toMatchObject({ kind: 'image' })
  })

  it('keeps a single file without text as a file message', async () => {
    const sent: MessageContent[] = []
    const composer = create(sent)
    composer.addAttachment(attachment('a', 'application/pdf'))
    await composer.submit()
    expect(sent[0]).toMatchObject({ kind: 'file', attachmentId: 'att_a' })
  })

  it('merges multiple attachments without text into one rich message', async () => {
    const sent: MessageContent[] = []
    const composer = create(sent)
    composer.addAttachment(attachment('a', 'image/png'))
    composer.addAttachment(attachment('b', 'image/png'))
    await composer.submit()
    expect(sent).toHaveLength(1)
    expect(sent[0]).toMatchObject({
      kind: 'rich',
      text: '',
      attachments: [{ kind: 'image' }, { kind: 'image' }]
    })
  })

  it('merges text and attachments into one rich message', async () => {
    const sent: MessageContent[] = []
    const composer = create(sent)
    composer.text.value = '图文一起发'
    composer.addAttachment(attachment('a', 'application/pdf'))
    await composer.submit()
    expect(sent[0]).toMatchObject({
      kind: 'rich',
      text: '图文一起发',
      attachments: [{ kind: 'file', attachmentId: 'att_a' }]
    })
  })

  it('does not allow code mode to send attachments', async () => {
    const sent: MessageContent[] = []
    const composer = create(sent)
    composer.text.value = 'const a = 1'
    composer.codeMode.value = true
    composer.addAttachment(attachment('a', 'application/pdf'))
    expect(composer.canSend.value).toBe(false)
    expect(await composer.submit()).toBe(false)
    expect(sent).toHaveLength(0)
  })

  it('sends a sticker as a standalone image without clearing the draft', async () => {
    const sent: MessageContent[] = []
    const composer = create(sent)
    composer.text.value = '保留草稿'
    const ok = await composer.sendSticker({
      url: '/design-assets/stickers/smile.svg',
      name: '贴纸 · 微笑'
    })
    expect(ok).toBe(true)
    expect(sent[0]).toMatchObject({
      kind: 'image',
      url: '/design-assets/stickers/smile.svg'
    })
    expect(composer.text.value).toBe('保留草稿')
  })
})
