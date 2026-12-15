<script setup lang="ts">
import type { ComposerAttachment } from '../../features/im/useComposer'
import AppIcon from '../ui/AppIcon.vue'

defineProps<{
  items: ComposerAttachment[]
}>()

const emit = defineEmits<{
  remove: [token: string]
  retry: [token: string]
  cancel: [token: string]
}>()

const STATUS_LABEL: Record<ComposerAttachment['status'], string> = {
  staged: '等待上传',
  uploading: '上传中',
  uploaded: '已上传',
  failed: '上传失败'
}

function statusLabel(status: ComposerAttachment['status']): string {
  return STATUS_LABEL[status]
}

function formatSize(size: number): string {
  if (!size) return ''
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`
  return `${(size / (1024 * 1024)).toFixed(1)} MB`
}

function isImage(item: ComposerAttachment): boolean {
  return item.mime.startsWith('image/')
}
</script>

<template>
  <ul v-if="items.length" class="attach-queue" data-testid="attachment-queue">
    <li
      v-for="item in items"
      :key="item.token"
      class="attach-queue__item"
      :class="`is-${item.status}`"
    >
      <span class="attach-icon" aria-hidden="true">
        <AppIcon :name="isImage(item) ? 'image' : 'folder'" :size="18" />
      </span>

      <div class="attach-body">
        <div class="attach-top">
          <strong :title="item.name">{{ item.name }}</strong>
          <span class="attach-size">{{ formatSize(item.size) }}</span>
        </div>
        <div class="attach-status">
          <span>{{ statusLabel(item.status) }}</span>
          <span v-if="item.status === 'uploading'">{{ Math.round(item.progress) }}%</span>
          <span v-if="item.status === 'failed' && item.error" class="attach-error" :title="item.error">
            {{ item.error }}
          </span>
        </div>
        <div v-if="item.status === 'uploading' || item.status === 'failed'" class="attach-bar">
          <span
            :style="{ width: `${item.status === 'failed' ? 100 : Math.max(4, item.progress)}%` }"
          />
        </div>
      </div>

      <div class="attach-actions">
        <button
          v-if="item.status === 'uploading'"
          type="button"
          @click="emit('cancel', item.token)"
        >
          取消
        </button>
        <button v-else-if="item.status === 'failed'" type="button" @click="emit('retry', item.token)">
          重试
        </button>
        <button
          type="button"
          class="attach-remove"
          aria-label="移除附件"
          title="移除附件"
          @click="emit('remove', item.token)"
        >
          <AppIcon name="close" :size="14" />
        </button>
      </div>
    </li>
  </ul>
</template>

<style scoped>
.attach-queue {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

.attach-queue__item {
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 56px;
  padding: 9px 10px;
  border: 1px solid var(--ds-color-border, #e6e8eb);
  border-radius: 9px;
  background: #fbfcfd;
  font-size: 12px;
}

.attach-queue__item.is-failed {
  border-color: #f3c4c0;
  background: #fffafa;
}

.attach-icon {
  width: 32px;
  height: 32px;
  border-radius: 7px;
  display: grid;
  place-items: center;
  background: #eef1f4;
  color: #5f6670;
  flex-shrink: 0;
}

.attach-body {
  flex: 1;
  min-width: 0;
  display: grid;
  gap: 3px;
}

.attach-top {
  display: flex;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
}

.attach-top strong {
  flex: 1;
  min-width: 0;
  font-size: 12.5px;
  font-weight: 600;
  color: #3d444d;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.attach-size {
  flex-shrink: 0;
  font-size: 11px;
  color: #9aa3af;
}

.attach-status {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11px;
  color: #8b93a1;
  min-width: 0;
}

.is-failed .attach-status {
  color: #d92d20;
}

.attach-error {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.attach-bar {
  height: 3px;
  border-radius: 2px;
  background: #e9edf2;
  overflow: hidden;
}

.attach-bar span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: linear-gradient(90deg, #10ad76, #0c9665);
  transition: width 160ms ease;
}

.is-failed .attach-bar span {
  background: #f04438;
}

.attach-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

.attach-actions button {
  border: 0;
  background: transparent;
  color: #5f6670;
  font: inherit;
  font-size: 11.5px;
  padding: 4px 6px;
  border-radius: 6px;
  cursor: pointer;
}

.attach-actions button:hover {
  background: #eef1f4;
  color: #1f2329;
}

.attach-actions .attach-remove {
  display: grid;
  place-items: center;
  width: 26px;
  height: 26px;
  padding: 0;
  color: #8b93a1;
}

.attach-queue :deep(.app-icon) {
  background: transparent;
  color: inherit;
}
</style>
