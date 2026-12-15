import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import RichMessage from '../../src/components/chat/RichMessage.vue'
import type { RichMessageAttachment } from '../../shared/codec'

const attachments: RichMessageAttachment[] = [
  {
    key: 'i1',
    kind: 'image',
    url: 'https://cdn.example/a.png',
    name: 'a.png',
    mime: 'image/png'
  },
  {
    key: 'i2',
    kind: 'image',
    url: 'https://cdn.example/b.png',
    name: 'b.png',
    mime: 'image/png'
  },
  {
    key: 'f1',
    kind: 'file',
    url: '',
    name: 'spec.pdf',
    size: 2048,
    mime: 'application/pdf',
    attachmentId: 'att_f'
  }
]

describe('RichMessage', () => {
  it('renders text, image grid and file cards', () => {
    const wrapper = mount(RichMessage, {
      props: { text: '这里是说明 `inline`', attachments, roomId: '20001' }
    })
    expect(wrapper.text()).toContain('这里是说明')
    expect(wrapper.find('.inline-code').text()).toBe('inline')
    expect(wrapper.findAll('.rich-image')).toHaveLength(2)
    expect(wrapper.find('.rich-file__name').text()).toBe('spec.pdf')
  })

  it('emits gallery payload for image clicks', async () => {
    const wrapper = mount(RichMessage, { props: { text: '', attachments } })
    await wrapper.findAll('.rich-image')[1]!.trigger('click')
    expect(wrapper.emitted('preview-gallery')?.[0]?.[0]).toEqual({
      urls: ['https://cdn.example/a.png', 'https://cdn.example/b.png'],
      index: 1
    })
  })

  it('emits download metadata for files', async () => {
    const wrapper = mount(RichMessage, {
      props: { text: '', attachments, roomId: '20001' }
    })
    await wrapper.find('.rich-file__download').trigger('click')
    expect(wrapper.emitted('download')?.[0]?.[0]).toEqual({
      url: undefined,
      name: 'spec.pdf',
      attachmentId: 'att_f',
      roomId: '20001'
    })
  })

  it('uses the bare layout when there is no text', () => {
    const wrapper = mount(RichMessage, { props: { text: '  ', attachments } })
    expect(wrapper.classes()).toContain('rich-message--bare')
  })
})
