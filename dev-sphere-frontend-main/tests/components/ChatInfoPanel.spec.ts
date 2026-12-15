import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import ChatInfoPanel from '../../src/components/chat/ChatInfoPanel.vue'
import { useConversationStore } from '../../src/stores/conversationStore'

describe('ChatInfoPanel', () => {
  it('renders group overview tabs', async () => {
    setActivePinia(createPinia())
    const conversations = useConversationStore()
    conversations.upsert({
      id: '20001',
      type: 1,
      name: '前端开发组',
      avatar: '',
      lastContent: '',
      activeTime: Date.now(),
      unreadNum: 0,
      memberCount: 12
    })

    const wrapper = mount(ChatInfoPanel, {
      props: { roomId: '20001' },
      global: {
        stubs: {
          AppAvatar: true,
          AppIcon: true,
          AppState: true
        }
      }
    })

    expect(wrapper.text()).toContain('前端开发组')
    expect(wrapper.text()).toContain('群聊信息')
    expect(wrapper.text()).toContain('概览')
  })
})
