<script setup lang="ts">
import { computed } from 'vue'
import type { RichMessageAttachment } from '../../../shared/codec'
import AppIcon from '../ui/AppIcon.vue'
import InlineCodeText from './InlineCodeText.vue'

const props = defineProps<{
  text: string
  attachments: RichMessageAttachment[]
  roomId?: string
}>()

const emit = defineEmits<{
  download: [
    payload: { url?: string; name?: string; attachmentId?: string; roomId?: string }
  ]
  'preview-gallery': [payload: { urls: string[]; index: number }]
}>()

const images = computed(() =>
  props.attachments.filter((item): item is RichMessageAttachment & { kind: 'image' } => item.kind === 'image')
)
const files = computed(() =>
  props.attachments.filter((item): item is RichMessageAttachment & { kind: 'file' } => item.kind === 'file')
)
const previewImages = computed(() => images.value.filter((item) => Boolean(item.url)))
const shownImages = computed(() => images.value.slice(0, 9))
const hiddenCount = computed(() => Math.max(images.value.length - shownImages.value.length, 0))
const gridColumns = computed(() => (images.value.length >= 3 ? 3 : Math.max(images.value.length, 1)))

function formatSize(size?: number): string {
  if (!size) return ''
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`
  return `${(size / (1024 * 1024)).toFixed(1)} MB`
}

function openImage(image: RichMessageAttachment): void {
  if (!image.url) {
    download(image)
    return
  }
  const index = previewImages.value.findIndex((item) => item.key === image.key)
  if (index < 0) return
  emit('preview-gallery', {
    urls: previewImages.value.map((item) => item.url),
    index
  })
}

function download(item: RichMessageAttachment): void {
  emit('download', {
    url: item.url || undefined,
    name: item.name,
    attachmentId: item.attachmentId,
    roomId: props.roomId
  })
}
</script>

<template>
  <div class="rich-message" :class="{ 'rich-message--bare': !text.trim() }">
    <InlineCodeText v-if="text.trim()" class="rich-message__text" :text="text" />

    <div
      v-if="shownImages.length"
      class="rich-message__images"
      :data-count="images.length"
      :style="{ gridTemplateColumns: `repeat(${gridColumns}, minmax(0, 1fr))` }"
    >
      <button
        v-for="(image, index) in shownImages"
        :key="image.key"
        type="button"
        class="rich-image"
        :class="{ 'rich-image--single': images.length === 1 }"
        :aria-label="image.url ? `查看图片 ${image.name}` : `下载图片 ${image.name}`"
        @click="openImage(image)"
      >
        <img
          v-if="image.url"
          :src="image.url"
          :alt="image.name"
          loading="lazy"
          decoding="async"
        />
        <span v-else class="rich-image__missing">
          <AppIcon name="image" :size="20" />
          <span>{{ image.name }}</span>
        </span>
        <span v-if="hiddenCount > 0 && index === shownImages.length - 1" class="rich-image__more">
          +{{ hiddenCount }}
        </span>
      </button>
    </div>

    <div v-if="files.length" class="rich-message__files">
      <div v-for="file in files" :key="file.key" class="rich-file">
        <span class="rich-file__icon" aria-hidden="true">
          <AppIcon name="folder" :size="18" />
        </span>
        <span class="rich-file__meta">
          <span class="rich-file__name" :title="file.name">{{ file.name }}</span>
          <span class="rich-file__sub">
            {{ formatSize(file.size) || '文件' }}
            <template v-if="file.mime"> · {{ file.mime }}</template>
          </span>
        </span>
        <button
          type="button"
          class="rich-file__download"
          aria-label="下载文件"
          title="下载文件"
          @click="download(file)"
        >
          <AppIcon name="download" :size="16" />
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.rich-message {
  display: inline-flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  max-width: 100%;
}

.rich-message__text {
  margin: 0;
  font-size: 15px;
  line-height: 1.55;
  color: var(--ds-chat-text, #1f2329);
}

.rich-message__images {
  display: grid;
  gap: 4px;
  width: 320px;
  max-width: 100%;
  min-width: 0;
  overflow: hidden;
  border-radius: 8px;
}

.rich-message__images[data-count='1'] {
  width: auto;
  max-width: 320px;
}

.rich-message__images[data-count='2'] {
  width: 320px;
}

.rich-message__images[data-count='3'],
.rich-message__images[data-count='4'],
.rich-message__images[data-count='5'],
.rich-message__images[data-count='6'],
.rich-message__images[data-count='7'],
.rich-message__images[data-count='8'],
.rich-message__images[data-count='9'] {
  width: 296px;
}

.rich-image {
  position: relative;
  display: block;
  min-width: 0;
  padding: 0;
  border: 0;
  background: #eef1f4;
  cursor: zoom-in;
  overflow: hidden;
  aspect-ratio: 1;
}

.rich-image--single {
  aspect-ratio: auto;
  max-width: 320px;
  max-height: 320px;
  border-radius: 8px;
}

.rich-image img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.rich-image--single img {
  width: auto;
  height: auto;
  max-width: 320px;
  max-height: 320px;
  object-fit: contain;
}

.rich-image__missing {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 100%;
  min-height: 92px;
  color: #8b93a1;
  font-size: 11px;
}

.rich-image__more {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  background: rgb(15 23 42 / 42%);
  color: #fff;
  font-size: 18px;
  font-weight: 600;
}

.rich-message__files {
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: 420px;
  max-width: 100%;
}

.rich-file {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 9px 11px;
  border: 1px solid var(--ds-color-border, #e6e8eb);
  border-radius: 9px;
  background: #fff;
  min-width: 0;
}

.rich-file__icon {
  width: 34px;
  height: 34px;
  border-radius: 8px;
  display: grid;
  place-items: center;
  background: #eef1f4;
  color: #5f6670;
  flex-shrink: 0;
}

.rich-file__meta {
  flex: 1;
  min-width: 0;
  display: grid;
  gap: 2px;
}

.rich-file__name {
  font-size: 13px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.rich-file__sub {
  font-size: 11px;
  color: #8b93a1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.rich-file__download {
  border: 0;
  background: transparent;
  color: #8b93a1;
  cursor: pointer;
  padding: 4px;
  border-radius: 6px;
  display: grid;
  place-items: center;
  flex-shrink: 0;
}

.rich-file__download:hover {
  background: #eef1f4;
  color: var(--ds-color-accent-strong, #0c9665);
}

.rich-message :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

@media (max-width: 560px) {
  .rich-message__images {
    width: 100%;
  }

  .rich-message__images[data-count='1'] {
    max-width: 100%;
  }

  .rich-image--single img {
    max-width: 100%;
  }

  .rich-message__files {
    width: 100%;
  }
}
</style>
