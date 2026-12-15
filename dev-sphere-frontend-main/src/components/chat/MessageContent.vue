<script setup lang="ts">
import { computed } from 'vue'
import type { MessageContent } from '../../features/im/types'
import { isStickerUrl } from '../../features/im/stickerData'
import { formatCallRecordText } from '../../utils/callRecord'
import AppIcon from '../ui/AppIcon.vue'
import CodeMessage from './CodeMessage.vue'
import InlineCodeText from './InlineCodeText.vue'
import RichMessage from './RichMessage.vue'

const props = defineProps<{
  content: MessageContent
  roomId?: string
  /** Used to pick 已取消 / 对方已取消 for call record cards. */
  selfId?: string
  senderId?: string
}>()

const callRecord = computed(() => {
  if (props.content.kind !== 'call-record') return null
  const isSelf = Boolean(props.selfId) && props.selfId === props.senderId
  return {
    media: props.content.media,
    text: formatCallRecordText(props.content.summary, { isSelf })
  }
})

const emit = defineEmits<{
  download: [
    payload: { url?: string; name?: string; attachmentId?: string; roomId?: string }
  ]
  preview: [url: string]
  'preview-gallery': [payload: { urls: string[]; index: number }]
}>()

function formatSize(size?: number): string {
  if (!size) return ''
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`
  return `${(size / (1024 * 1024)).toFixed(1)} MB`
}

function emitDownload(url?: string, name?: string, attachmentId?: string): void {
  emit('download', {
    url: url || undefined,
    name,
    attachmentId,
    roomId: props.roomId
  })
}
</script>

<template>
  <div class="msg-content" :data-kind="content.kind">
    <InlineCodeText v-if="content.kind === 'text'" class="msg-content__text" :text="content.text" />
    <CodeMessage
      v-else-if="content.kind === 'code'"
      :code="content.code"
      :language="content.language"
    />
    <RichMessage
      v-else-if="content.kind === 'rich'"
      :text="content.text"
      :attachments="content.attachments"
      :room-id="roomId"
      @download="emit('download', $event)"
      @preview-gallery="emit('preview-gallery', $event)"
    />
    <img
      v-else-if="content.kind === 'image' && content.url && isStickerUrl(content.url)"
      class="msg-content__sticker"
      :src="content.url"
      alt="贴纸"
      loading="lazy"
    />
    <button
      v-else-if="content.kind === 'image' && content.url"
      type="button"
      class="msg-content__image"
      @click="emit('preview', content.url)"
    >
      <img :src="content.url" alt="图片消息" loading="lazy" />
    </button>
    <div
      v-else-if="content.kind === 'image'"
      class="msg-content__image-placeholder"
    >
      <span>{{ content.name || '图片附件' }}</span>
      <button
        v-if="content.attachmentId"
        type="button"
        class="file-download"
        @click="emitDownload(undefined, content.name || 'image', content.attachmentId)"
      >
        下载
      </button>
    </div>
    <div v-else-if="content.kind === 'file'" class="msg-content__file">
      <span class="file-icon" aria-hidden="true">FILE</span>
      <span class="file-meta">
        <span class="file-name" :title="content.name">{{ content.name }}</span>
        <span class="file-sub">
          {{ formatSize(content.size) || '文件' }}
          <template v-if="content.mime"> · {{ content.mime }}</template>
          <template v-if="!content.url && content.attachmentId"> · 私有附件</template>
        </span>
      </span>
      <button
        type="button"
        class="file-download"
        aria-label="下载文件"
        @click="emitDownload(content.url, content.name, content.attachmentId)"
      >
        <AppIcon name="download" :size="16" />
      </button>
    </div>
    <p v-else-if="content.kind === 'recalled'" class="msg-content__recalled">
      {{ content.text }}
    </p>
    <p v-else-if="content.kind === 'call-record'" class="msg-content__call">
      <AppIcon :name="callRecord?.media === 'video' ? 'camera' : 'phone'" :size="16" />
      <span>{{ callRecord?.text }}</span>
    </p>
    <p v-else class="msg-content__unsupported">
      {{ content.summary }}
    </p>
  </div>
</template>

<style scoped>
.msg-content__text,
.msg-content__recalled,
.msg-content__call,
.msg-content__unsupported {
  margin: 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  word-break: break-word;
  font-size: 15px;
  line-height: 1.55;
  color: var(--ds-chat-text, #1f2329);
}

.msg-content__recalled,
.msg-content__unsupported {
  color: var(--ds-color-muted);
  font-style: italic;
}

.msg-content__call {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--ds-color-muted);
}

.msg-content__image {
  display: block;
  width: 100%;
  border: 0;
  padding: 0;
  background: transparent;
  cursor: zoom-in;
}

.msg-content__image img {
  width: 100%;
  height: auto;
  max-height: 400px;
  object-fit: contain;
  border-radius: 8px;
  display: block;
}

.msg-content__sticker {
  width: 148px;
  height: 148px;
  max-width: 100%;
  object-fit: contain;
  display: block;
}

.msg-content__image-placeholder {
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 10px 12px;
  border: 1px dashed var(--ds-color-border);
  border-radius: 10px;
  color: var(--ds-color-muted);
  font-size: 13px;
}

.msg-content__file {
  display: flex;
  align-items: center;
  gap: 10px;
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 10px;
  padding: 10px 12px;
  min-width: 220px;
  max-width: min(420px, 100%);
}

.file-icon {
  width: 36px;
  height: 36px;
  border-radius: 8px;
  background: #fde8e8;
  color: #b42318;
  display: grid;
  place-items: center;
  font-size: 11px;
  font-weight: 700;
  flex-shrink: 0;
}

.file-meta {
  min-width: 0;
  flex: 1;
  display: grid;
  gap: 2px;
}

.file-name {
  font-weight: 600;
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.file-sub {
  color: var(--ds-color-muted);
  font-size: 12px;
}

.file-download {
  border: 0;
  background: transparent;
  color: var(--ds-color-accent);
  cursor: pointer;
  padding: 4px;
  display: grid;
  place-items: center;
  font-size: 12px;
}
</style>
