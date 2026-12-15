import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import MessageTimeline from '../../src/components/chat/MessageTimeline.vue'
import type { Message } from '../../src/features/im/types'

const messages: Message[] = [
  {
    localKey: 'm1',
    roomId: 'r1',
    senderId: 'u1',
    senderName: '林予',
    content: { kind: 'text', text: 'hello' },
    state: 'sent',
    createdAt: 1
  },
  {
    localKey: 'm2',
    roomId: 'r1',
    senderId: 'u2',
    senderName: '我',
    content: { kind: 'text', text: 'world' },
    state: 'failed',
    createdAt: 2,
    error: { code: 'x', message: 'fail', retryable: true }
  }
]

describe('MessageTimeline', () => {
  it('renders stable localKey and retry for failed messages', async () => {
    setActivePinia(createPinia())
    const wrapper = mount(MessageTimeline, {
      props: {
        roomId: 'r1',
        selfId: 'u2',
        messages
      },
      global: {
        stubs: { AppState: true }
      }
    })

    expect(wrapper.find('[data-local-key="m1"]').exists()).toBe(true)
    expect(wrapper.find('[data-local-key="m2"]').exists()).toBe(true)
    await wrapper.get('button.retry').trigger('click')
    expect(wrapper.emitted('retry')?.[0]).toEqual(['m2'])
  })

  it('falls back to self/peer avatars when message omits senderAvatar', () => {
    setActivePinia(createPinia())
    const thin: Message[] = [
      {
        localKey: 'peer',
        roomId: 'r1',
        senderId: 'u1',
        content: { kind: 'text', text: 'hi' },
        state: 'sent',
        createdAt: 1
      },
      {
        localKey: 'self',
        roomId: 'r1',
        senderId: 'u2',
        content: { kind: 'text', text: 'yo' },
        state: 'sent',
        createdAt: 2
      }
    ]
    const wrapper = mount(MessageTimeline, {
      props: {
        roomId: 'r1',
        selfId: 'u2',
        selfAvatar: 'https://cdn.example.com/me.png',
        selfName: '我',
        peerAvatar: 'https://cdn.example.com/peer.png',
        peerName: '阿飞',
        messages: thin
      },
      global: {
        stubs: { AppState: true }
      }
    })
    const imgs = wrapper.findAll('img')
    expect(imgs.map((img) => img.attributes('src'))).toEqual([
      'https://cdn.example.com/peer.png',
      'https://cdn.example.com/me.png'
    ])
    expect(wrapper.text()).toContain('阿飞')
    expect(wrapper.text()).toContain('我')
  })
})
