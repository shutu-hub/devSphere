import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick } from 'vue'
import EmojiStickerPanel from '../../src/components/chat/EmojiStickerPanel.vue'
import { EMOJI_STORAGE_KEY } from '../../src/features/im/emojiData'

let anchor: HTMLButtonElement

beforeEach(() => {
  localStorage.removeItem(EMOJI_STORAGE_KEY)
  anchor = document.createElement('button')
  document.body.appendChild(anchor)
})

afterEach(() => {
  anchor.remove()
  localStorage.removeItem(EMOJI_STORAGE_KEY)
})

describe('EmojiStickerPanel', () => {
  it('inserts an emoji and records it in recent', async () => {
    const wrapper = mount(EmojiStickerPanel, {
      props: { open: true, anchorEl: anchor },
      attachTo: document.body
    })
    await nextTick()
    const cell = document.querySelector<HTMLButtonElement>('.emoji-cell')
    expect(cell).not.toBeNull()
    cell!.click()
    await nextTick()

    const emitted = wrapper.emitted('select-emoji')
    expect(emitted).toHaveLength(1)
    expect(String(emitted?.[0]?.[0]).length).toBeGreaterThan(0)
    const recent = JSON.parse(localStorage.getItem(EMOJI_STORAGE_KEY) || '[]') as string[]
    expect(recent[0]).toBe(emitted?.[0]?.[0])
    wrapper.unmount()
  })

  it('sends a sticker from the sticker tab', async () => {
    const wrapper = mount(EmojiStickerPanel, {
      props: { open: true, anchorEl: anchor },
      attachTo: document.body
    })
    await nextTick()
    const tab = [...document.querySelectorAll<HTMLButtonElement>('.emoji-panel__tabs button')].find(
      (el) => el.textContent?.includes('贴纸')
    )
    tab!.click()
    await nextTick()
    const sticker = document.querySelector<HTMLButtonElement>('.sticker-cell')
    expect(sticker).not.toBeNull()
    sticker!.click()
    await nextTick()

    expect(wrapper.emitted('select-sticker')?.[0]?.[0]).toMatchObject({
      id: 'smile',
      url: '/design-assets/stickers/smile.svg'
    })
    wrapper.unmount()
  })

  it('closes on Escape', async () => {
    const wrapper = mount(EmojiStickerPanel, {
      props: { open: true, anchorEl: anchor },
      attachTo: document.body
    })
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    await nextTick()
    expect(wrapper.emitted('close')).toHaveLength(1)
    wrapper.unmount()
  })
})
