<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  EMOJI_CATEGORIES,
  EMOJI_RECENT_LIMIT,
  EMOJI_STORAGE_KEY,
  type EmojiCategory
} from '../../features/im/emojiData'
import { STICKERS, type StickerItem } from '../../features/im/stickerData'
import AppIcon from '../ui/AppIcon.vue'

const props = defineProps<{
  open: boolean
  anchorEl: HTMLElement | null
}>()

const emit = defineEmits<{
  close: []
  'select-emoji': [emoji: string]
  'select-sticker': [sticker: StickerItem]
}>()

const PANEL_WIDTH = 344
const PANEL_HEIGHT = 392
const MARGIN = 12

const panelRef = ref<HTMLElement | null>(null)
const activeTab = ref<'emoji' | 'sticker'>('emoji')
const activeCategory = ref('recent')
const recent = ref<string[]>(loadRecent())
const style = ref<Record<string, string>>({ left: '0px', top: '0px', width: `${PANEL_WIDTH}px` })

const categories = computed<EmojiCategory[]>(() => {
  const list: EmojiCategory[] = []
  if (recent.value.length) {
    list.push({ id: 'recent', label: '最近', icon: '🕘', emojis: recent.value })
  }
  return [...list, ...EMOJI_CATEGORIES]
})

const currentEmojis = computed(() => {
  if (activeCategory.value === 'recent') return recent.value
  return categories.value.find((item) => item.id === activeCategory.value)?.emojis ?? []
})

function loadRecent(): string[] {
  if (typeof localStorage === 'undefined') return []
  try {
    const raw = localStorage.getItem(EMOJI_STORAGE_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw) as unknown
    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === 'string').slice(0, EMOJI_RECENT_LIMIT)
      : []
  } catch {
    return []
  }
}

function persistRecent(): void {
  if (typeof localStorage === 'undefined') return
  try {
    localStorage.setItem(EMOJI_STORAGE_KEY, JSON.stringify(recent.value))
  } catch {
    // quota/private mode: recent list is still valid for this session
  }
}

function position(): void {
  if (!props.open) return
  const anchor = props.anchorEl
  if (!anchor) return
  const rect = anchor.getBoundingClientRect()
  // Keep the floating panel inside the chat column instead of drifting over
  // the conversation list when the composer button sits near its left edge.
  const boundary = anchor.closest<HTMLElement>('.chat-box')?.getBoundingClientRect()
  const minLeft = Math.max(MARGIN, (boundary?.left ?? 0) + 8)
  const maxRight = Math.min(
    window.innerWidth - MARGIN,
    (boundary?.right ?? window.innerWidth) - 8
  )
  const width = Math.min(PANEL_WIDTH, Math.max(240, maxRight - minLeft))
  const left = Math.min(
    Math.max(rect.left + rect.width / 2 - width / 2, minLeft),
    maxRight - width
  )
  const above = rect.top - PANEL_HEIGHT - 10
  const top =
    above >= MARGIN
      ? above
      : Math.min(rect.bottom + 10, window.innerHeight - PANEL_HEIGHT - MARGIN)
  style.value = {
    left: `${Math.round(left)}px`,
    top: `${Math.max(MARGIN, Math.round(top))}px`,
    width: `${Math.round(width)}px`
  }
}

function chooseEmoji(emoji: string): void {
  recent.value = [emoji, ...recent.value.filter((item) => item !== emoji)].slice(
    0,
    EMOJI_RECENT_LIMIT
  )
  persistRecent()
  if (activeCategory.value === 'recent') {
    // keep the recent tab alive
    activeCategory.value = 'recent'
  }
  emit('select-emoji', emoji)
}

function chooseSticker(sticker: StickerItem): void {
  emit('select-sticker', sticker)
}

function onPointerDown(event: PointerEvent): void {
  if (!props.open) return
  const target = event.target
  if (!(target instanceof Node)) return
  if (panelRef.value?.contains(target)) return
  if (props.anchorEl?.contains(target)) return
  emit('close')
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && props.open) emit('close')
}

watch(
  () => props.open,
  async (open) => {
    if (!open) return
    activeTab.value = 'emoji'
    // Open on a full category; "最近使用" stays available as the first rail item.
    activeCategory.value = EMOJI_CATEGORIES[0]!.id
    await nextTick()
    position()
  },
  { immediate: true }
)

onMounted(() => {
  document.addEventListener('pointerdown', onPointerDown)
  document.addEventListener('keydown', onKeydown)
  window.addEventListener('resize', position)
})

onUnmounted(() => {
  document.removeEventListener('pointerdown', onPointerDown)
  document.removeEventListener('keydown', onKeydown)
  window.removeEventListener('resize', position)
})
</script>

<template>
  <Teleport to="body">
    <Transition name="emoji-panel">
      <section
        v-if="open"
        ref="panelRef"
        class="emoji-panel"
        :style="style"
        role="dialog"
        aria-label="表情与贴纸"
      >
        <header class="emoji-panel__head">
          <div class="emoji-panel__tabs" role="tablist" aria-label="表情类型">
            <button
              type="button"
              role="tab"
              :aria-selected="activeTab === 'emoji'"
              :class="{ active: activeTab === 'emoji' }"
              @click="activeTab = 'emoji'"
            >
              表情
            </button>
            <button
              type="button"
              role="tab"
              :aria-selected="activeTab === 'sticker'"
              :class="{ active: activeTab === 'sticker' }"
              @click="activeTab = 'sticker'"
            >
              贴纸
            </button>
          </div>
          <button type="button" class="emoji-panel__close" aria-label="关闭表情面板" @click="emit('close')">
            <AppIcon name="close" :size="15" />
          </button>
        </header>

        <template v-if="activeTab === 'emoji'">
          <div class="emoji-panel__cats" role="tablist" aria-label="表情分类">
            <button
              v-for="category in categories"
              :key="category.id"
              type="button"
              role="tab"
              :aria-selected="activeCategory === category.id"
              :class="{ active: activeCategory === category.id }"
              :title="category.label"
              @click="activeCategory = category.id"
            >
              {{ category.icon }}
            </button>
          </div>
          <div class="emoji-panel__grid">
            <button
              v-for="(emoji, index) in currentEmojis"
              :key="`${emoji}-${index}`"
              type="button"
              class="emoji-cell"
              :aria-label="emoji"
              @click="chooseEmoji(emoji)"
            >
              {{ emoji }}
            </button>
            <p v-if="!currentEmojis.length" class="emoji-panel__empty">暂无最近使用的表情</p>
          </div>
        </template>

        <div v-else class="emoji-panel__stickers">
          <button
            v-for="sticker in STICKERS"
            :key="sticker.id"
            type="button"
            class="sticker-cell"
            :title="sticker.label"
            :aria-label="`发送贴纸：${sticker.label}`"
            @click="chooseSticker(sticker)"
          >
            <img :src="sticker.url" :alt="sticker.label" loading="lazy" />
          </button>
        </div>

        <footer class="emoji-panel__foot">
          <span>{{ activeTab === 'emoji' ? '点击表情插入到光标位置' : '点击贴纸直接发送' }}</span>
          <span class="emoji-panel__brand">DevSphere</span>
        </footer>
      </section>
    </Transition>
  </Teleport>
</template>

<style scoped>
.emoji-panel {
  position: fixed;
  z-index: 70;
  display: flex;
  flex-direction: column;
  height: 392px;
  padding: 10px 12px 0;
  border: 1px solid #eef0f2;
  border-radius: 14px;
  background: #fff;
  box-shadow:
    0 22px 48px rgb(15 23 42 / 16%),
    0 3px 8px rgb(15 23 42 / 6%);
  overflow: hidden;
}

.emoji-panel__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 2px 2px 8px;
}

.emoji-panel__tabs {
  display: flex;
  gap: 4px;
  padding: 3px;
  border-radius: 9px;
  background: #f2f4f7;
}

.emoji-panel__tabs button {
  border: 0;
  background: transparent;
  color: #6f7682;
  font: inherit;
  font-size: 12.5px;
  padding: 5px 12px;
  border-radius: 7px;
  cursor: pointer;
}

.emoji-panel__tabs button.active {
  background: #fff;
  color: #1f2329;
  font-weight: 600;
  box-shadow: 0 1px 2px rgb(15 23 42 / 8%);
}

.emoji-panel__close {
  border: 0;
  background: transparent;
  color: #8b93a1;
  width: 28px;
  height: 28px;
  display: grid;
  place-items: center;
  border-radius: 7px;
  cursor: pointer;
}

.emoji-panel__close:hover {
  background: #f2f4f7;
  color: #1f2329;
}

.emoji-panel__cats {
  display: flex;
  gap: 2px;
  padding: 2px 0 8px;
  border-bottom: 1px solid #f0f2f5;
  overflow-x: auto;
  scrollbar-width: none;
}

.emoji-panel__cats button {
  flex-shrink: 0;
  width: 34px;
  height: 30px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  font-size: 17px;
  cursor: pointer;
  filter: grayscale(0.25);
}

.emoji-panel__cats button:hover {
  background: #f4f7fb;
}

.emoji-panel__cats button.active {
  background: var(--ds-chat-accent-soft, #e4f7ee);
  filter: none;
}

.emoji-panel__grid {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: grid;
  grid-template-columns: repeat(8, minmax(0, 1fr));
  align-content: start;
  gap: 2px;
  padding: 8px 0;
  scrollbar-width: thin;
  scrollbar-color: #dde2e9 transparent;
}

.emoji-cell {
  height: 36px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  font-size: 22px;
  line-height: 1;
  cursor: pointer;
  transition: background 100ms ease, transform 100ms ease;
}

.emoji-cell:hover {
  background: #f1f4f8;
  transform: translateY(-1px);
}

.emoji-panel__empty {
  grid-column: 1 / -1;
  margin: 24px 0;
  text-align: center;
  font-size: 12px;
  color: #9aa3af;
}

.emoji-panel__stickers {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  padding: 12px 2px;
  scrollbar-width: thin;
}

.sticker-cell {
  border: 0;
  border-radius: 12px;
  background: #f7f9fb;
  padding: 6px;
  cursor: pointer;
  transition: transform 120ms ease, box-shadow 120ms ease, background 120ms ease;
}

.sticker-cell:hover {
  transform: translateY(-2px);
  background: #fff;
  box-shadow: 0 8px 20px rgb(15 23 42 / 12%);
}

.sticker-cell img {
  width: 100%;
  aspect-ratio: 1;
  object-fit: contain;
  display: block;
}

.emoji-panel__foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  height: 32px;
  border-top: 1px solid #f0f2f5;
  color: #9aa3af;
  font-size: 11px;
}

.emoji-panel__brand {
  color: #c3c9d2;
  letter-spacing: 0.06em;
}

.emoji-panel :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

.emoji-panel-enter-active,
.emoji-panel-leave-active {
  transition: opacity 120ms ease, transform 120ms ease;
}

.emoji-panel-enter-from,
.emoji-panel-leave-to {
  opacity: 0;
  transform: translateY(6px) scale(0.98);
}

@media (max-width: 560px) {
  .emoji-panel {
    height: 340px;
  }

  .emoji-panel__grid {
    grid-template-columns: repeat(7, minmax(0, 1fr));
  }

  .emoji-panel__stickers {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
}
</style>
