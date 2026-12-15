<script setup lang="ts">
import { computed } from 'vue'
import type { ReplyPreview } from '../../features/im/types'
import { MESSAGE_ACTION_COPY } from '../../features/im/messageActions'

const props = defineProps<{
  preview: ReplyPreview
  /** Sender name of the quoted message when known. */
  senderName?: string
}>()

const emit = defineEmits<{
  locate: [messageId: string]
}>()

const placeholder = computed(() => {
  if (props.preview.recalled) return MESSAGE_ACTION_COPY.quoteRecalled
  if (props.preview.deleted) return MESSAGE_ACTION_COPY.quoteDeleted
  return ''
})

const text = computed(
  () => placeholder.value || props.preview.snippet.trim() || '引用消息'
)

/** Full quote shown on hover: "sender: content". */
const tooltip = computed(() =>
  props.senderName ? `${props.senderName}：${text.value}` : text.value
)
</script>

<template>
  <button
    type="button"
    class="quote-block"
    :class="{ muted: Boolean(placeholder) }"
    :title="tooltip"
    :disabled="preview.recalled || preview.deleted"
    @click.stop="emit('locate', preview.messageId)"
  >
    <span v-if="senderName" class="quote-block__name">{{ senderName }}</span>
    <span class="quote-block__text">{{ text }}</span>
  </button>
</template>

<style scoped>
.quote-block {
  display: block;
  width: 100%;
  margin-bottom: 6px;
  padding: 6px 8px;
  border: 0;
  border-left: 3px solid var(--ds-chat-quote-border, #10ad76);
  border-radius: 6px;
  background: var(--ds-chat-quote-bg, #eaf8f1);
  text-align: left;
  cursor: pointer;
}

.quote-block:disabled {
  cursor: default;
}

.quote-block__name {
  display: block;
  font-size: 11px;
  font-weight: 600;
  color: var(--ds-chat-accent-strong, #0c9665);
}

.quote-block__text {
  display: block;
  font-size: 12px;
  color: var(--ds-chat-quote-text, #4c6a5d);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Recalled / deleted quotes degrade to neutral grey, keeping the green reserved
   for readable content. */
.quote-block.muted {
  border-left-color: #cfd6dd;
  background: rgb(15 23 42 / 5%);
}

.quote-block.muted .quote-block__text {
  font-style: italic;
  color: #9aa1a9;
}
</style>
