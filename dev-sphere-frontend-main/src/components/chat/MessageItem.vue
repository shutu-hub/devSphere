<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import type { Message } from '../../features/im/types'
import { isStickerUrl } from '../../features/im/stickerData'
import { isRawId, quoteSnippet } from '../../stores/messageActionStore'
import { useMessageStore } from '../../stores/messageStore'
import AppAvatar from '../ui/AppAvatar.vue'
import AppIcon from '../ui/AppIcon.vue'
import MessageContent from './MessageContent.vue'
import QuoteBlock from './QuoteBlock.vue'

const props = defineProps<{
  message: Message
  selfId: string
  /** Fallback when history/WS omit the current user's avatar. */
  selfAvatar?: string
  selfName?: string
  /** DM peer fallback when message.senderAvatar is empty. */
  peerAvatar?: string
  peerName?: string
  /** Multi-select mode: checkbox on the left, context menu suppressed. */
  selecting?: boolean
  selected?: boolean
  /** ISO time of a pending reminder (bell badge). */
  reminderAt?: string | null
  /** Cached translation for the current target language. */
  translation?: {
    text: string
    provider?: string | null
    cached: boolean
    language: string
  } | null
}>()

const emit = defineEmits<{
  retry: [localKey: string]
  reedit: [text: string]
  download: [
    payload: { url?: string; name?: string; attachmentId?: string; roomId?: string }
  ]
  preview: [url: string]
  'preview-gallery': [payload: { urls: string[]; index: number }]
  /** Avatar click → open the sender's profile page. */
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
  'toggle-select': [localKey: string]
  'locate-quote': [messageId: string]
}>()

const isSelf = computed(() => props.message.senderId === props.selfId)

const messageStore = useMessageStore()

/**
 * WS/history payloads only carry `replyToMessageId` (the server does not ship a
 * quote snippet), so resolve the quoted content from the local timeline.
 */
const quoteSource = computed(() => {
  const preview = props.message.replyPreview
  if (!preview) return undefined
  return messageStore.findByServerId(preview.messageId)
})

const resolvedQuote = computed(() => {
  const preview = props.message.replyPreview
  if (!preview) return null
  if (preview.recalled || preview.deleted || preview.snippet.trim()) return preview
  const source = quoteSource.value
  if (!source) return preview
  if (source.content.kind === 'recalled') return { ...preview, snippet: '', recalled: true }
  return { ...preview, snippet: quoteSnippet(source) }
})

const quoteSenderName = computed(() => {
  const preview = props.message.replyPreview
  if (!preview) return undefined
  const source = quoteSource.value
  const fromUserId = preview.fromUserId ?? source?.senderId
  // Unknown author: never guess (a wrong name is worse than none).
  if (!fromUserId) return undefined
  const fromSelf = String(fromUserId) === String(props.selfId)
  const raw =
    source?.senderName?.trim() ||
    (fromSelf ? props.selfName?.trim() : props.peerName?.trim()) ||
    ''
  return raw && !isRawId(raw) ? raw : undefined
})

const displayName = computed(() => {
  const fromMessage = props.message.senderName?.trim()
  if (fromMessage) return fromMessage
  if (isSelf.value && props.selfName?.trim()) return props.selfName.trim()
  if (!isSelf.value && props.peerName?.trim()) return props.peerName.trim()
  return props.message.senderId
})

const displayAvatar = computed(() => {
  const fromMessage = props.message.senderAvatar?.trim()
  if (fromMessage) return fromMessage
  if (isSelf.value) return props.selfAvatar?.trim() || undefined
  return props.peerAvatar?.trim() || undefined
})
const reeditText = computed(() =>
  props.message.content.kind === 'recalled' ? props.message.content.reeditText : undefined
)
const isBareContent = computed(() => {
  const content = props.message.content
  if (content.kind === 'code' || content.kind === 'file') return true
  if (content.kind === 'rich') return !content.text.trim()
  if (content.kind === 'image') return isStickerUrl(content.url)
  return false
})

const hasMedia = computed(() => {
  const content = props.message.content
  return content.kind === 'image' && !isStickerUrl(content.url)
})

const showTranslated = ref(false)
const canTranslate = computed(
  () => props.message.content.kind === 'text' || props.message.content.kind === 'code'
)
const translating = computed(() => Boolean(props.translation) && canTranslate.value)

watch(
  () => props.translation?.text,
  () => {
    showTranslated.value = false
  }
)

const bubbleRef = ref<HTMLElement | null>(null)
const longPressTimer = ref<number | null>(null)
const LONG_PRESS_MS = 480

function statusLabel(state: Message['state']): string {
  switch (state) {
    case 'queued':
    case 'sending':
      return '发送中'
    case 'accepted':
      return '已接收'
    case 'sent':
      return ''
    case 'failed':
      return '发送失败'
    case 'unknown':
      return '状态未知'
  }
}

function formatTime(ts: number): string {
  if (!ts) return ''
  const d = new Date(ts)
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

function clearLongPress(): void {
  if (longPressTimer.value != null) {
    window.clearTimeout(longPressTimer.value)
    longPressTimer.value = null
  }
}

function emitOpenActions(x: number, y: number, pointerType: 'mouse' | 'touch'): void {
  const el = bubbleRef.value
  if (!el) return
  if (props.selecting) return
  const rect = el.getBoundingClientRect()
  emit('open-actions', {
    localKey: props.message.localKey,
    x,
    y,
    anchorRect: {
      left: rect.left,
      top: rect.top,
      right: rect.right,
      bottom: rect.bottom,
      width: rect.width,
      height: rect.height
    },
    pointerType
  })
}

function onContextMenu(event: MouseEvent): void {
  event.preventDefault()
  event.stopPropagation()
  emitOpenActions(event.clientX, event.clientY, 'mouse')
}

function onMoreClick(event: MouseEvent): void {
  event.preventDefault()
  event.stopPropagation()
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  emitOpenActions(rect.left, rect.bottom + 4, 'mouse')
}

function onTouchStart(event: TouchEvent): void {
  const touch = event.touches[0]
  if (!touch) return
  clearLongPress()
  longPressTimer.value = window.setTimeout(() => {
    longPressTimer.value = null
    emitOpenActions(touch.clientX, touch.clientY, 'touch')
  }, LONG_PRESS_MS)
}

function onTouchEnd(): void {
  clearLongPress()
}

onUnmounted(() => clearLongPress())
</script>

<template>
  <article
    v-if="message.content.kind === 'recalled'"
    class="message-item message-item--recall"
    :data-local-key="message.localKey"
    :data-state="message.state"
  >
    <p class="recall-line">
      <span>{{ message.content.text }}</span>
      <button
        v-if="isSelf && reeditText"
        type="button"
        class="recall-reedit"
        @click="emit('reedit', reeditText!)"
      >
        重新编辑
      </button>
    </p>
  </article>
  <article
    v-else
    class="message-item"
    :class="{ self: isSelf, 'has-media': hasMedia, selecting: selecting, 'is-selected': selected }"
    :data-local-key="message.localKey"
    :data-state="message.state"
  >
    <label v-if="selecting" class="message-item__check" :aria-label="selected ? '取消选择' : '选择消息'">
      <input
        type="checkbox"
        :checked="selected"
        @change="emit('toggle-select', message.localKey)"
      />
    </label>
    <button
      type="button"
      class="message-item__avatar"
      :title="`查看 ${displayName} 的主页`"
      :aria-label="`查看 ${displayName} 的主页`"
      @click="
        emit('open-profile', {
          userId: message.senderId,
          name: displayName,
          avatar: displayAvatar
        })
      "
    >
      <AppAvatar :name="displayName" :src="displayAvatar" :size="42" />
    </button>
    <div class="message-item__main">
      <div class="message-item__meta">
        <span class="message-item__name">{{ displayName }}</span>
        <span class="message-item__time">{{ formatTime(message.createdAt) }}</span>
        <span v-if="reminderAt" class="message-item__reminder" title="已设置提醒">
          <AppIcon name="bell" :size="12" />
        </span>
      </div>
      <div class="message-item__row">
        <div
          ref="bubbleRef"
          class="message-item__bubble"
          :class="{ bare: isBareContent }"
          @contextmenu="onContextMenu"
          @touchstart.passive="onTouchStart"
          @touchend="onTouchEnd"
          @touchcancel="onTouchEnd"
          @touchmove="onTouchEnd"
        >
          <QuoteBlock
            v-if="resolvedQuote"
            :preview="resolvedQuote"
            :sender-name="quoteSenderName"
            @locate="emit('locate-quote', $event)"
          />
          <div v-if="translating && showTranslated" class="message-item__translation">
            <p class="message-item__translation-text">{{ translation?.text }}</p>
            <div class="message-item__translation-meta">
              <span>
                {{ translation?.language }} · {{ translation?.provider || 'translator' }}
                <template v-if="translation?.cached"> · 缓存</template>
              </span>
              <button type="button" @click="showTranslated = false">原文</button>
            </div>
          </div>
          <MessageContent
            v-else
            :content="message.content"
            :room-id="message.roomId"
            :self-id="selfId"
            :sender-id="message.senderId"
            @download="emit('download', $event)"
            @preview="emit('preview', $event)"
            @preview-gallery="emit('preview-gallery', $event)"
          />
          <button
            v-if="translating && !showTranslated"
            type="button"
            class="message-item__translate-toggle"
            @click="showTranslated = true"
          >
            查看译文
          </button>
          <div v-if="message.state !== 'sent'" class="message-item__status">
            <span>{{ statusLabel(message.state) }}</span>
            <button
              v-if="message.state === 'failed' || message.state === 'unknown'"
              type="button"
              class="retry"
              @click="emit('retry', message.localKey)"
            >
              重试
            </button>
          </div>
          <p v-if="message.error" class="message-item__error">{{ message.error.message }}</p>
        </div>
        <button
          v-if="!selecting"
          type="button"
          class="message-item__more"
          aria-label="消息操作"
          title="更多操作"
          @click="onMoreClick"
        >
          <AppIcon name="more" :size="16" />
        </button>
      </div>
    </div>
  </article>
</template>

<style scoped>
.message-item {
  display: flex;
  gap: 12px;
  width: 100%;
  max-width: 100%;
  min-width: 0;
}

.message-item--recall {
  max-width: none;
  width: 100%;
  justify-content: center;
}

.message-item__check {
  flex-shrink: 0;
  align-self: center;
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
}

.message-item__check input {
  width: 16px;
  height: 16px;
  cursor: pointer;
  accent-color: var(--ds-chat-accent, #10ad76);
}

.message-item.is-selected .message-item__bubble {
  box-shadow: 0 0 0 2px var(--ds-chat-accent, #10ad76);
}

.message-item__reminder {
  display: inline-flex;
  align-items: center;
  color: var(--ds-chat-accent, #10ad76);
}

.message-item__translation {
  display: grid;
  gap: 6px;
}

.message-item__translation-text {
  margin: 0;
  font-size: 14px;
  line-height: 1.6;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.message-item__translation-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 11px;
  color: #8a9099;
}

.message-item__translation-meta button,
.message-item__translate-toggle {
  border: 0;
  background: transparent;
  color: var(--ds-chat-accent, #10ad76);
  font-size: 11px;
  cursor: pointer;
  padding: 0;
}

.message-item__translate-toggle {
  margin-top: 4px;
}

/* Temporary highlight when a search hit / quoted message is located. */
.message-item.is-located .message-item__bubble {
  animation: msg-locate 2s ease-out;
}

@keyframes msg-locate {
  0%,
  55% {
    box-shadow: 0 0 0 2px var(--ds-chat-accent, #10ad76);
  }
  100% {
    box-shadow: none;
  }
}

.recall-line {
  margin: 4px 0;
  font-size: 13px;
  color: var(--ds-color-muted);
  text-align: center;
}

.recall-reedit {
  margin-left: 8px;
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  cursor: pointer;
  padding: 0;
  font-size: 13px;
}

.message-item.self {
  flex-direction: row-reverse;
}

/* Avatar doubles as the entry point to the sender's profile page. */
.message-item__avatar {
  flex-shrink: 0;
  align-self: flex-start;
  padding: 0;
  border: 0;
  border-radius: 10px;
  background: transparent;
  cursor: pointer;
  line-height: 0;
  transition: opacity 0.12s ease;
}

.message-item__avatar:hover {
  opacity: 0.82;
}

.message-item__avatar:focus-visible {
  outline: 2px solid var(--ds-chat-accent, #10ad76);
  outline-offset: 2px;
}

.message-item__main {
  min-width: 0;
  max-width: min(640px, calc(100% - 56px));
  display: grid;
  gap: 4px;
}

.message-item.self .message-item__main {
  justify-items: end;
}

.message-item.has-media .message-item__main {
  width: min(392px, calc(100% - 56px));
}

.message-item.has-media .message-item__bubble {
  width: 100%;
}

.message-item__meta {
  display: flex;
  gap: 8px;
  align-items: baseline;
  font-size: 11px;
  color: var(--ds-chat-text-muted, #8a9099);
}

.message-item.self .message-item__meta {
  flex-direction: row-reverse;
}

.message-item__name {
  color: #5f6670;
  font-weight: 600;
}

.message-item__row {
  display: flex;
  align-items: flex-start;
  gap: 4px;
  min-width: 0;
}

.message-item.self .message-item__row {
  flex-direction: row-reverse;
}

.message-item__bubble {
  background: var(--ds-bubble-in, #f1f2f4);
  border-radius: var(--ds-bubble-radius, 10px);
  padding: 10px 13px;
  position: relative;
  min-width: 0;
  max-width: 100%;
  overflow-wrap: anywhere;
  word-break: break-word;
}

.message-item.self .message-item__bubble {
  background: var(--ds-bubble-out, #d8f5e5);
}

.message-item__bubble.bare,
.message-item.self .message-item__bubble.bare {
  background: transparent;
  padding: 0;
}

/* Code cards are a fixed 420px wide; without this cap the <pre> scrollWidth
   becomes the bubble's max-content and leaves an empty band right of the code. */
.message-item__bubble.bare:has([data-kind='code']) {
  max-width: min(420px, 100%);
}

.message-item :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

.message-item__more {
  opacity: 0;
  border: 0;
  background: transparent;
  color: #8a9099;
  cursor: pointer;
  padding: 4px;
  border-radius: 6px;
  display: grid;
  place-items: center;
  transition: opacity 120ms ease, background 120ms ease;
}

.message-item:hover .message-item__more,
.message-item__more:focus-visible {
  opacity: 1;
}

.message-item__more:hover {
  background: var(--ds-chat-accent-soft, #e4f7ee);
  color: var(--ds-chat-accent-strong, #0c9665);
}

.message-item__status {
  margin-top: 6px;
  display: flex;
  gap: 8px;
  align-items: center;
  font-size: 12px;
  color: var(--ds-color-muted);
}

.message-item.self .message-item__status {
  justify-content: flex-end;
}

.retry {
  border: 0;
  background: transparent;
  color: var(--ds-color-accent);
  cursor: pointer;
  padding: 0;
  font-size: 12px;
}

.message-item__error {
  margin: 4px 0 0;
  color: var(--ds-color-danger);
  font-size: 12px;
}

@media (pointer: coarse) {
  .message-item__more {
    opacity: 1;
  }
}
</style>
