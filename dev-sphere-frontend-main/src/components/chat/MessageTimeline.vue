<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import type { Message } from '../../features/im/types'
import { useMessageScroll } from '../../features/im/useMessageScroll'
import { useMessageStore } from '../../stores/messageStore'
import AppState from '../ui/AppState.vue'
import MessageItem from './MessageItem.vue'

const props = defineProps<{
  roomId: string | null
  selfId: string
  messages: Message[]
  selfAvatar?: string
  selfName?: string
  peerAvatar?: string
  peerName?: string
  /** Multi-select mode state, mirrored from the action store. */
  selecting?: boolean
  selectedKeys?: string[]
  /** messageId → pending reminder ISO time (bell badge). */
  reminders?: Record<string, string>
  /** localKey → translation for the active target language. */
  translations?: Record<string, { text: string; provider?: string | null; cached: boolean; language: string }>
}>()

const emit = defineEmits<{
  retry: [localKey: string]
  reedit: [text: string]
  download: [
    payload: { url?: string; name?: string; attachmentId?: string; roomId?: string }
  ]
  preview: [url: string]
  'preview-gallery': [payload: { urls: string[]; index: number }]
  'open-profile': [payload: { userId: string; name?: string; avatar?: string }]
  'open-actions': [
    payload: {
      localKey: string
      x: number
      y: number
      anchorRect: {
        left: number
        top: number
        right: number
        bottom: number
        width: number
        height: number
      }
      pointerType: 'mouse' | 'touch'
    }
  ]
  'menu-dismiss': []
  'toggle-select': [localKey: string]
  'locate-quote': [messageId: string]
}>()

const messageStore = useMessageStore()
const container = ref<HTMLElement | null>(null)
const content = ref<HTMLElement | null>(null)

const history = computed(() =>
  props.roomId ? messageStore.ensureHistory(props.roomId) : null
)

const scroll = useMessageScroll({
  container,
  onReachTop: () => {
    if (!props.roomId || !history.value?.hasMore || history.value.loading) return
    scroll.captureAnchor()
    void messageStore.loadHistory(props.roomId).then(() => scroll.restoreAnchor())
  }
})

watch(
  () => props.messages.length,
  async (len, prev) => {
    if (len > (prev ?? 0)) await scroll.scrollToBottom()
  }
)

watch(
  () => props.roomId,
  async () => {
    emit('menu-dismiss')
    await scroll.scrollToBottom(true)
  }
)

let resizeObserver: ResizeObserver | null = null

onMounted(() => {
  void scroll.scrollToBottom(true)
  // The composer grows with multi-line input and the detail panel can open,
  // both shrink the timeline. Keep pinned readers at the bottom, but never
  // yank users who are reading history.
  if (typeof ResizeObserver !== 'undefined') {
    resizeObserver = new ResizeObserver(() => {
      void scroll.scrollToBottom()
    })
    if (container.value) resizeObserver.observe(container.value)
    // Content growth (images, code blocks, new bubbles) matters too: the
    // scroll container's own box stays the same height.
    if (content.value) resizeObserver.observe(content.value)
  }
})

onUnmounted(() => {
  resizeObserver?.disconnect()
  resizeObserver = null
})

function onScroll(): void {
  scroll.onScroll()
  emit('menu-dismiss')
}
</script>

<template>
  <section class="timeline">
    <div
      ref="container"
      class="timeline__scroll"
      data-testid="message-timeline"
      @scroll="onScroll"
    >
      <div ref="content" class="timeline__content">
        <div v-if="history?.loading" class="timeline__hint">加载历史…</div>
        <AppState
          v-if="history?.error"
          status="error"
          title="历史加载失败"
          :description="history.error.message"
          @retry="roomId && messageStore.loadHistory(roomId)"
        />
        <div
          v-else-if="!history?.loading && !messages.length"
          class="timeline__empty"
        >
          <p>还没有消息</p>
          <span>发送第一条消息开始对话</span>
        </div>
        <MessageItem
          v-for="message in messages"
          :key="message.localKey"
          :message="message"
          :self-id="selfId"
          :self-avatar="selfAvatar"
          :self-name="selfName"
          :peer-avatar="peerAvatar"
          :peer-name="peerName"
          :selecting="selecting"
          :selected="selectedKeys?.includes(message.localKey)"
          :reminder-at="reminders?.[message.serverId ?? message.localKey] ?? null"
          :translation="translations?.[message.localKey] ?? null"
          @retry="emit('retry', $event)"
          @reedit="emit('reedit', $event)"
          @download="emit('download', $event)"
          @preview="emit('preview', $event)"
          @preview-gallery="emit('preview-gallery', $event)"
          @open-profile="emit('open-profile', $event)"
          @open-actions="emit('open-actions', $event)"
          @toggle-select="emit('toggle-select', $event)"
          @locate-quote="emit('locate-quote', $event)"
        />
      </div>
    </div>
  </section>
</template>

<style scoped>
.timeline {
  flex: 1;
  min-height: 0;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.timeline__scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: var(--ds-chat-message-pad-y, 22px) var(--ds-chat-message-pad-x, 26px);
  scrollbar-gutter: stable;
  overscroll-behavior: contain;
  scrollbar-width: thin;
  scrollbar-color: var(--ds-chat-track, #d3d7dd) transparent;
}

.timeline__content {
  display: flex;
  flex-direction: column;
  gap: var(--ds-chat-message-gap, 14px);
  min-height: 100%;
  min-width: 0;
  /* Short conversations hug the composer instead of floating at the top and
     leaving a wall of empty space below the last bubble. */
  justify-content: flex-end;
}

.timeline__scroll::-webkit-scrollbar {
  width: 8px;
}

.timeline__scroll::-webkit-scrollbar-thumb {
  background: var(--ds-chat-track, #d3d7dd);
  border-radius: 4px;
}

.timeline__scroll::-webkit-scrollbar-track {
  background: transparent;
}

.timeline__hint {
  color: var(--ds-chat-text-muted);
  font-size: 12px;
  text-align: center;
  padding: 8px;
}

.timeline__empty {
  margin: auto;
  display: grid;
  gap: 4px;
  place-items: center;
  padding: 24px 12px;
  color: var(--ds-chat-text-muted);
  text-align: center;
}

.timeline__empty p {
  margin: 0;
  color: #7d838c;
  font-size: 13px;
}

.timeline__empty span {
  font-size: 12px;
  color: #a2a8b1;
}
</style>
