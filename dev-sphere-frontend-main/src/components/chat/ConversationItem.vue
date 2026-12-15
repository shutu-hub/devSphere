<script setup lang="ts">
import type { Conversation } from '../../features/im/types'
import AppAvatar from '../ui/AppAvatar.vue'
import AppIcon from '../ui/AppIcon.vue'

defineProps<{
  conversation: Conversation
  active: boolean
}>()

const emit = defineEmits<{
  select: [roomId: string]
}>()

function formatTime(ts: number): string {
  if (!ts) return ''
  const d = new Date(ts)
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}
</script>

<template>
  <li>
    <button
      type="button"
      class="conv-item"
      :class="{ active, unread: conversation.unreadNum > 0, muted: conversation.muted }"
      :aria-current="active ? 'true' : undefined"
      @click="emit('select', conversation.id)"
    >
      <AppAvatar
        class="conv-item__avatar"
        :name="conversation.name"
        :src="conversation.avatar"
        :size="48"
      />
      <span class="conv-item__body">
        <span class="conv-item__row">
          <span class="conv-item__name-wrap">
            <AppIcon
              v-if="conversation.pinned"
              class="conv-item__tag"
              name="pin"
              :size="12"
            />
            <span class="conv-item__name">{{ conversation.name }}</span>
          </span>
          <span class="conv-item__time">{{ formatTime(conversation.activeTime) }}</span>
        </span>
        <span class="conv-item__row">
          <span class="conv-item__preview">
            <template v-if="conversation.draft">草稿：{{ conversation.draft }}</template>
            <template v-else>{{ conversation.lastContent || '暂无消息' }}</template>
          </span>
          <span class="conv-item__flags">
            <AppIcon
              v-if="conversation.muted"
              class="conv-item__mute"
              name="mute"
              :size="13"
            />
            <span v-if="conversation.unreadNum > 0" class="conv-item__badge">
              {{ conversation.unreadNum > 99 ? '99+' : conversation.unreadNum }}
            </span>
          </span>
        </span>
      </span>
    </button>
  </li>
</template>

<style scoped>
.conv-item {
  --conv-sub: #8a9099;
  position: relative;
  width: 100%;
  min-height: 84px;
  display: flex;
  gap: 12px;
  align-items: center;
  padding: 12px 16px;
  border: 0;
  background: transparent;
  text-align: left;
  cursor: pointer;
  color: var(--ds-chat-text);
  transition: background 120ms ease;
}

.conv-item:hover {
  background: var(--ds-chat-list-hover);
}

.conv-item:focus-visible {
  outline: 2px solid var(--ds-chat-accent);
  outline-offset: -2px;
}

.conv-item.active {
  --conv-sub: rgba(255, 255, 255, 0.82);
  background: var(--ds-conversation-active);
  color: #fff;
}

.conv-item.active:hover {
  background: var(--ds-chat-accent-strong, #0c9665);
}

.conv-item__avatar {
  flex-shrink: 0;
}

.conv-item.active .conv-item__avatar {
  box-shadow: 0 0 0 1px rgba(255, 255, 255, 0.28);
}

.conv-item__body {
  min-width: 0;
  flex: 1;
  display: grid;
  gap: 6px;
}

.conv-item__row {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  align-items: center;
  min-width: 0;
}

.conv-item__name-wrap {
  display: flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.conv-item__tag {
  color: var(--conv-sub);
}

.conv-item__name {
  font-weight: 600;
  font-size: 15px;
  line-height: 1.3;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.conv-item__time {
  color: var(--conv-sub);
  font-size: 12px;
  flex-shrink: 0;
}

.conv-item__preview {
  flex: 1;
  min-width: 0;
  color: var(--conv-sub);
  font-size: 13px;
  line-height: 1.4;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.conv-item__flags {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.conv-item__mute {
  color: var(--conv-sub);
}

.conv-item__badge {
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  border-radius: 999px;
  background: #f5222d;
  color: #fff;
  font-size: 11px;
  line-height: 18px;
  text-align: center;
  display: inline-grid;
  place-items: center;
  flex-shrink: 0;
}

.conv-item.active .conv-item__badge {
  background: #fff;
  color: var(--ds-chat-accent-strong, #0c9665);
}

.conv-item :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

@media (max-width: 768px) {
  .conv-item {
    padding: 12px 14px;
  }
}
</style>
