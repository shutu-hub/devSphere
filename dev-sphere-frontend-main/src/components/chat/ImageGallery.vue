<script setup lang="ts">
import { computed, onMounted, onUnmounted } from 'vue'
import AppIcon from '../ui/AppIcon.vue'

const props = defineProps<{
  urls: string[]
  index: number
}>()

const emit = defineEmits<{
  close: []
  'update:index': [index: number]
}>()

const current = computed(() => props.urls[props.index] ?? '')
const hasPrev = computed(() => props.index > 0)
const hasNext = computed(() => props.index < props.urls.length - 1)

function step(delta: number): void {
  const next = Math.min(Math.max(props.index + delta, 0), props.urls.length - 1)
  if (next !== props.index) emit('update:index', next)
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.preventDefault()
    emit('close')
  } else if (event.key === 'ArrowLeft') {
    event.preventDefault()
    step(-1)
  } else if (event.key === 'ArrowRight') {
    event.preventDefault()
    step(1)
  }
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onUnmounted(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <Teleport to="body">
    <div class="gallery" role="dialog" aria-modal="true" aria-label="图片预览" @click.self="emit('close')">
      <button type="button" class="gallery__close" aria-label="关闭预览" @click="emit('close')">
        <AppIcon name="close" :size="20" />
      </button>
      <button
        v-if="hasPrev"
        type="button"
        class="gallery__nav gallery__nav--prev"
        aria-label="上一张"
        @click.stop="step(-1)"
      >
        <AppIcon name="chevron-right" :size="22" />
      </button>
      <figure class="gallery__figure" @click.stop>
        <img :src="current" alt="图片预览" />
        <figcaption v-if="urls.length > 1">{{ index + 1 }} / {{ urls.length }}</figcaption>
      </figure>
      <button
        v-if="hasNext"
        type="button"
        class="gallery__nav gallery__nav--next"
        aria-label="下一张"
        @click.stop="step(1)"
      >
        <AppIcon name="chevron-right" :size="22" />
      </button>
    </div>
  </Teleport>
</template>

<style scoped>
.gallery {
  position: fixed;
  inset: 0;
  z-index: 80;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 56px 84px;
  background: rgb(12 18 25 / 84%);
  animation: gallery-in 140ms ease-out;
}

.gallery__figure {
  margin: 0;
  width: min(92vw, 1000px);
  max-width: 100%;
  max-height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
}

.gallery__figure img {
  width: auto;
  height: auto;
  max-width: 100%;
  max-height: 82vh;
  border-radius: 10px;
  box-shadow: 0 24px 60px rgb(0 0 0 / 35%);
  object-fit: contain;
}

.gallery__figure figcaption {
  color: rgb(255 255 255 / 78%);
  font-size: 12px;
  letter-spacing: 0.04em;
}

.gallery__close,
.gallery__nav {
  border: 0;
  background: rgb(255 255 255 / 12%);
  color: #fff;
  width: 40px;
  height: 40px;
  border-radius: 50%;
  display: grid;
  place-items: center;
  cursor: pointer;
  transition: background 120ms ease;
}

.gallery__close {
  position: absolute;
  top: 18px;
  right: 18px;
}

.gallery__nav {
  position: absolute;
  top: 50%;
  transform: translateY(-50%);
}

.gallery__nav--prev {
  left: 22px;
}

.gallery__nav--next {
  right: 22px;
}

.gallery__close:hover,
.gallery__nav:hover {
  background: rgb(255 255 255 / 22%);
}

.gallery__nav--prev :deep(.app-icon) {
  transform: rotate(180deg);
}

.gallery :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

@keyframes gallery-in {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

@media (max-width: 560px) {
  .gallery {
    padding: 64px 14px 48px;
  }

  .gallery__nav {
    width: 34px;
    height: 34px;
  }

  .gallery__nav--prev {
    left: 6px;
  }

  .gallery__nav--next {
    right: 6px;
  }
}
</style>
