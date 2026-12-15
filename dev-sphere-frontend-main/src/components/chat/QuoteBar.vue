<script setup lang="ts">
import { computed } from 'vue'
import { isRawId } from '../../stores/messageActionStore'
import type { ReplyTarget } from '../../stores/messageActionStore'
import AppIcon from '../ui/AppIcon.vue'

const props = defineProps<{
  target: ReplyTarget
}>()

const emit = defineEmits<{
  close: []
}>()

/** Hide raw snowflake ids so the bar never reads "引用 329215723325010". */
const senderName = computed(() => {
  const name = props.target.senderName?.trim() ?? ''
  return isRawId(name) ? '' : name
})

const snippet = computed(() => props.target.snippet?.trim() || '引用消息')

const title = computed(() => (senderName.value ? `引用 ${senderName.value}` : '引用消息'))
</script>

<template>
  <div class="quote-bar" role="note">
    <div class="quote-bar__main">
      <span class="quote-bar__title">{{ title }}</span>
      <span class="quote-bar__snippet">{{ snippet }}</span>
    </div>
    <button
      type="button"
      class="quote-bar__close"
      aria-label="取消引用"
      title="取消引用"
      @click="emit('close')"
    >
      <AppIcon name="close" :size="14" />
    </button>
  </div>
</template>

<style scoped>
.quote-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin: 0 0 6px;
  padding: 8px 10px;
  border-left: 3px solid var(--ds-chat-quote-border, #10ad76);
  border-radius: 6px;
  background: var(--ds-chat-quote-bg, #eaf8f1);
}

.quote-bar__main {
  display: grid;
  gap: 2px;
  min-width: 0;
  flex: 1;
}

.quote-bar__title {
  font-size: 11px;
  font-weight: 600;
  color: var(--ds-chat-accent, #10ad76);
}

.quote-bar__snippet {
  font-size: 12px;
  color: #5f6670;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.quote-bar__close {
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: #8a9099;
  cursor: pointer;
}

.quote-bar__close:hover {
  background: #e6ece9;
  color: #1f2329;
}
</style>
