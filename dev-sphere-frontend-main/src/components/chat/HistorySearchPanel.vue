<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { toErrorMessage } from '../../../shared/contracts'
import { mapSearchResults } from '../../features/im/mappers'
import type { SearchResult } from '../../features/im/types'
import { getPlatform } from '../../platform'
import AppAvatar from '../ui/AppAvatar.vue'
import AppIcon from '../ui/AppIcon.vue'

const props = withDefaults(
  defineProps<{
    open: boolean
    roomId: string
    /** Window caption, e.g. 与"林予"的聊天记录. */
    title?: string
    /** Pre-filled query, e.g. the text selected when 搜一搜 was triggered. */
    initialKeyword?: string
  }>(),
  { title: '聊天记录', initialKeyword: '' }
)

const emit = defineEmits<{
  close: []
  /** Jump to the hit in the timeline (messageId). */
  locate: [messageId: string]
}>()

type TabId = 'all' | 'file' | 'image' | 'link' | 'date'

const TABS: Array<{ id: TabId; label: string }> = [
  { id: 'all', label: '全部' },
  { id: 'file', label: '文件' },
  { id: 'image', label: '图片与视频' },
  { id: 'link', label: '链接' },
  { id: 'date', label: '日期' }
]

const LINK_RE = /https?:\/\/\S+/i

const keyword = ref('')
const tab = ref<TabId>('all')
const loading = ref(false)
const error = ref<string | null>(null)
const results = ref<SearchResult[]>([])
const inputRef = ref<HTMLInputElement | null>(null)

/* Window can be dragged by its title bar; offsets reset every time it opens. */
const dragOffset = ref({ x: 0, y: 0 })
const dragging = ref(false)
let dragStart = { x: 0, y: 0 }
let dragOrigin = { x: 0, y: 0 }

const windowStyle = computed(() => ({
  transform: `translate(${dragOffset.value.x}px, ${dragOffset.value.y}px)`
}))

function clampOffset(x: number, y: number): { x: number; y: number } {
  const limitX = Math.max(0, window.innerWidth / 2 - 90)
  const limitY = Math.max(0, window.innerHeight / 2 - 70)
  return {
    x: Math.min(limitX, Math.max(-limitX, x)),
    y: Math.min(limitY, Math.max(-limitY, y))
  }
}

function onTitlePointerDown(event: PointerEvent): void {
  if (event.button !== 0) return
  if ((event.target as HTMLElement).closest('.history-window__close')) return
  dragging.value = true
  dragStart = { x: event.clientX, y: event.clientY }
  dragOrigin = { ...dragOffset.value }
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
  event.preventDefault()
}

function onTitlePointerMove(event: PointerEvent): void {
  if (!dragging.value) return
  dragOffset.value = clampOffset(
    dragOrigin.x + (event.clientX - dragStart.x),
    dragOrigin.y + (event.clientY - dragStart.y)
  )
}

function onTitlePointerUp(event: PointerEvent): void {
  if (!dragging.value) return
  dragging.value = false
  const el = event.currentTarget as HTMLElement
  if (el.hasPointerCapture(event.pointerId)) el.releasePointerCapture(event.pointerId)
}

let debounceTimer: ReturnType<typeof setTimeout> | null = null
let searchSeq = 0

const hasKeyword = computed(() => keyword.value.trim().length > 0)

const visibleRows = computed(() => {
  const rows = results.value
  switch (tab.value) {
    case 'file':
      return rows.filter((row) => row.category === 'file')
    case 'image':
      return rows.filter((row) => row.category === 'image')
    case 'link':
      return rows.filter((row) => LINK_RE.test(row.summary))
    default:
      return rows
  }
})

/** 日期 tab groups every hit by calendar day instead of filtering. */
const dayGroups = computed(() => {
  const groups = new Map<string, SearchResult[]>()
  for (const row of results.value) {
    const key = dayKey(row.createdAt)
    const bucket = groups.get(key)
    if (bucket) bucket.push(row)
    else groups.set(key, [row])
  }
  return [...groups.entries()].map(([key, items]) => ({ key, label: dayLabel(key), items }))
})

function pad(value: number): string {
  return String(value).padStart(2, '0')
}

function formatHitTime(ts: number): string {
  if (!ts) return ''
  const d = new Date(ts)
  return `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日 ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

function dayKey(ts: number): string {
  const d = new Date(ts)
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}

function dayLabel(key: string): string {
  const [year, month, day] = key.split('-')
  return `${year}年${Number(month)}月${Number(day)}日`
}

async function search(): Promise<void> {
  const query = keyword.value.trim()
  if (!query || !props.roomId) {
    results.value = []
    error.value = null
    loading.value = false
    return
  }
  const token = ++searchSeq
  loading.value = true
  error.value = null
  try {
    const rows = await getPlatform().api.invoke('messages.search', {
      roomId: props.roomId,
      keyword: query
    })
    if (token !== searchSeq) return
    results.value = mapSearchResults(props.roomId, rows)
  } catch (err) {
    if (token !== searchSeq) return
    results.value = []
    error.value = toErrorMessage(err)
  } finally {
    if (token === searchSeq) loading.value = false
  }
}

function scheduleSearch(): void {
  if (debounceTimer) clearTimeout(debounceTimer)
  if (!hasKeyword.value) {
    searchSeq += 1
    results.value = []
    error.value = null
    loading.value = false
    return
  }
  debounceTimer = setTimeout(() => {
    debounceTimer = null
    void search()
  }, 300)
}

function clearKeyword(): void {
  keyword.value = ''
  scheduleSearch()
  void nextTick(() => inputRef.value?.focus())
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    event.stopPropagation()
    emit('close')
    return
  }
  if (event.key === 'Enter') {
    event.preventDefault()
    if (debounceTimer) {
      clearTimeout(debounceTimer)
      debounceTimer = null
    }
    void search()
  }
}

function resetState(): void {
  searchSeq += 1
  if (debounceTimer) {
    clearTimeout(debounceTimer)
    debounceTimer = null
  }
  keyword.value = ''
  tab.value = 'all'
  results.value = []
  error.value = null
  loading.value = false
  dragging.value = false
}

watch(
  () => props.open,
  (open) => {
    if (!open) {
      resetState()
      return
    }
    dragOffset.value = { x: 0, y: 0 }
    const seed = props.initialKeyword.trim()
    if (seed) {
      keyword.value = seed
      void search()
    }
    void nextTick(() => inputRef.value?.focus())
  },
  { immediate: true }
)

onBeforeUnmount(() => {
  if (debounceTimer) clearTimeout(debounceTimer)
  searchSeq += 1
})
</script>

<template>
  <Teleport to="body">
    <div
      v-if="open"
      class="history-window-backdrop"
      @click.self="emit('close')"
      @keydown="onKeydown"
    >
      <section
        class="history-window"
        :class="{ 'is-dragging': dragging }"
        role="dialog"
        aria-modal="true"
        :aria-label="title"
        data-testid="history-search"
        :style="windowStyle"
      >
        <header
          class="history-window__title"
          title="按住拖动窗口"
          @pointerdown="onTitlePointerDown"
          @pointermove="onTitlePointerMove"
          @pointerup="onTitlePointerUp"
          @pointercancel="onTitlePointerUp"
        >
          <h2>{{ title }}</h2>
          <button
            type="button"
            class="history-window__close"
            aria-label="关闭"
            title="关闭"
            @click="emit('close')"
          >
            <AppIcon name="close" :size="18" />
          </button>
        </header>

        <div class="history-window__bar">
          <div class="search-field">
            <AppIcon class="search-field__icon" name="search" :size="16" />
            <input
              ref="inputRef"
              v-model="keyword"
              type="search"
              placeholder="搜索"
              aria-label="搜索聊天记录"
              @input="scheduleSearch"
            />
            <button
              v-if="hasKeyword"
              type="button"
              class="search-field__clear"
              aria-label="清空关键词"
              title="清空"
              @click="clearKeyword"
            >
              <AppIcon name="close" :size="14" />
            </button>
          </div>
        </div>

        <nav class="history-window__tabs" aria-label="搜索分类">
          <button
            v-for="item in TABS"
            :key="item.id"
            type="button"
            class="search-tab"
            :class="{ 'is-active': tab === item.id }"
            :aria-pressed="tab === item.id"
            @click="tab = item.id"
          >
            {{ item.label }}
          </button>
        </nav>

        <div class="history-window__body">
          <p v-if="loading" class="hint">搜索中…</p>
          <div v-else-if="error" class="hint hint--error">
            <span>{{ error }}</span>
            <button type="button" class="hint__retry" @click="search">重试</button>
          </div>
          <p v-else-if="!hasKeyword" class="hint">输入关键词搜索该会话的聊天记录</p>
          <p v-else-if="!results.length" class="hint">没有找到相关内容</p>
          <template v-else-if="tab === 'date'">
            <section v-for="group in dayGroups" :key="group.key" class="day">
              <h3 class="day__label">{{ group.label }}</h3>
              <ul class="hits">
                <li
                  v-for="item in group.items"
                  :key="item.messageId"
                  class="hit"
                  role="button"
                  tabindex="0"
                  @click="emit('locate', item.messageId)"
                  @keydown.enter="emit('locate', item.messageId)"
                >
                  <AppAvatar
                    class="hit__avatar"
                    :name="item.senderName"
                    :src="item.senderAvatar"
                    :size="36"
                    round
                  />
                  <div class="hit__main">
                    <div class="hit__head">
                      <span class="hit__name">{{ item.senderName }}</span>
                      <span class="hit__time">{{ formatHitTime(item.createdAt) }}</span>
                    </div>
                    <p class="hit__text">{{ item.summary }}</p>
                    <img
                      v-if="item.thumbnailUrl"
                      class="hit__thumb"
                      :src="item.thumbnailUrl"
                      alt=""
                    />
                  </div>
                </li>
              </ul>
            </section>
          </template>
          <template v-else>
            <p v-if="!visibleRows.length" class="hint">该分类下没有相关内容</p>
            <ul v-else class="hits">
              <li
                v-for="item in visibleRows"
                :key="item.messageId"
                class="hit"
                role="button"
                tabindex="0"
                @click="emit('locate', item.messageId)"
                @keydown.enter="emit('locate', item.messageId)"
              >
                <AppAvatar
                  class="hit__avatar"
                  :name="item.senderName"
                  :src="item.senderAvatar"
                  :size="36"
                  round
                />
                <div class="hit__main">
                  <div class="hit__head">
                    <span class="hit__name">{{ item.senderName }}</span>
                    <span class="hit__time">{{ formatHitTime(item.createdAt) }}</span>
                  </div>
                  <p class="hit__text">{{ item.summary }}</p>
                  <img
                    v-if="item.thumbnailUrl"
                    class="hit__thumb"
                    :src="item.thumbnailUrl"
                    alt=""
                  />
                </div>
              </li>
            </ul>
          </template>
        </div>
      </section>
    </div>
  </Teleport>
</template>

<style scoped>
.history-window-backdrop {
  position: fixed;
  inset: 0;
  z-index: 45;
  display: grid;
  place-items: center;
  padding: 24px;
  background: rgb(21 37 60 / 32%);
}

/* Standalone window (not inline): fixed size, own title bar, internal scroll. */
.history-window {
  display: flex;
  flex-direction: column;
  width: min(620px, calc(100vw - 48px));
  height: min(720px, calc(100vh - 96px));
  min-height: 360px;
  overflow: hidden;
  border: 1px solid var(--ds-chat-border, #e3e5e8);
  border-radius: 12px;
  background: #fff;
  box-shadow: 0 18px 48px rgb(15 23 42 / 22%);
}

.history-window__title {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  height: 48px;
  padding: 0 12px 0 44px;
  border-bottom: 1px solid var(--ds-chat-border, #e3e5e8);
  background: #f7f8fa;
  flex-shrink: 0;
  cursor: move;
  user-select: none;
  touch-action: none;
}

.history-window.is-dragging .history-window__title {
  cursor: grabbing;
}

.history-window__title h2 {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--ds-chat-text, #1f2329);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.history-window__close {
  position: absolute;
  top: 7px;
  right: 10px;
  display: grid;
  place-items: center;
  width: 34px;
  height: 34px;
  padding: 0;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: #4d545d;
  cursor: pointer;
}

.history-window__close:hover {
  background: #e8ebee;
  color: #1f2329;
}

.history-window__bar {
  padding: 14px 20px 10px;
  flex-shrink: 0;
}

.search-field {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 42px;
  padding: 0 10px 0 12px;
  border: 1px solid var(--ds-chat-border, #e3e5e8);
  border-radius: 8px;
  background: #f7f8fa;
  transition: border-color 0.15s ease, background-color 0.15s ease, box-shadow 0.15s ease;
}

.search-field:focus-within {
  background: #fff;
  border-color: var(--ds-chat-accent, #10ad76);
  box-shadow: 0 0 0 3px rgb(16 173 118 / 12%);
}

/* Global `.app-icon` paints accent chips; the search chrome needs plain line
 * icons whose colour comes from their button. */
.history-window :deep(.app-icon) {
  background: transparent;
}

.search-field__icon {
  color: #8a9099;
}

.history-window__close :deep(.app-icon) {
  color: inherit;
}

.search-field__clear :deep(.app-icon) {
  color: #fff;
}

.search-field input {
  flex: 1;
  min-width: 0;
  border: 0;
  outline: none;
  background: transparent;
  font-size: 14px;
  color: var(--ds-chat-text, #1f2329);
}

.search-field input::placeholder {
  color: #a2a8b1;
}

.search-field input::-webkit-search-cancel-button {
  display: none;
}

.search-field__clear {
  display: grid;
  place-items: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: #dfe3e8;
  color: #fff;
  cursor: pointer;
  flex-shrink: 0;
}

.search-field__clear:hover {
  background: #c9cfd6;
}

.history-window__tabs {
  display: flex;
  align-items: center;
  gap: 22px;
  padding: 0 20px;
  overflow-x: auto;
  scrollbar-width: none;
  border-bottom: 1px solid var(--ds-chat-border, #e3e5e8);
  flex-shrink: 0;
}

.history-window__tabs::-webkit-scrollbar {
  display: none;
}

.search-tab {
  position: relative;
  padding: 9px 0 10px;
  border: 0;
  background: transparent;
  color: #5f6670;
  font-size: 13px;
  white-space: nowrap;
  cursor: pointer;
  flex-shrink: 0;
}

.search-tab:hover {
  color: #1f2329;
}

/* Selected category shares the green focus ring of the search field. */
.search-tab.is-active {
  color: var(--ds-chat-accent-strong, #0c9665);
  font-weight: 600;
}

.search-tab.is-active::after {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  bottom: -1px;
  height: 2px;
  border-radius: 1px;
  background: var(--ds-chat-accent, #10ad76);
}

.search-tab:focus-visible,
.history-window__close:focus-visible,
.search-field__clear:focus-visible,
.hint__retry:focus-visible {
  outline: 2px solid var(--ds-chat-accent, #10ad76);
  outline-offset: 2px;
}

.history-window__body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 4px 20px 12px;
}

.hint {
  margin: 0;
  padding: 24px 0;
  color: #8a9099;
  font-size: 13px;
  text-align: center;
}

.hint--error {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  color: #c0392b;
}

.hint__retry {
  border: 0;
  background: transparent;
  color: var(--ds-chat-accent, #10ad76);
  font-size: 13px;
  cursor: pointer;
  padding: 0;
}

.day + .day {
  margin-top: 6px;
}

.day__label {
  margin: 8px 0 4px;
  font-size: 12px;
  font-weight: 600;
  color: #8a9099;
}

.hits {
  list-style: none;
  margin: 0;
  padding: 0;
}

.hit {
  display: flex;
  gap: 10px;
  padding: 10px 0;
  border-bottom: 1px solid var(--ds-chat-divider, #eef0f2);
  cursor: pointer;
}

.hit:hover,
.hit:focus-visible {
  background: #f7f9fb;
  outline: none;
}

.hit:last-child {
  border-bottom: 0;
}

.hit__avatar {
  margin-top: 2px;
}

.hit__main {
  flex: 1;
  min-width: 0;
}

.hit__head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
}

.hit__name {
  font-size: 13px;
  font-weight: 600;
  color: #5f6670;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.hit__time {
  font-size: 11px;
  color: #a2a8b1;
  flex-shrink: 0;
}

.hit__text {
  margin: 4px 0 0;
  font-size: 13px;
  line-height: 1.6;
  color: var(--ds-chat-text, #1f2329);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
  overflow-wrap: anywhere;
}

.hit__thumb {
  display: block;
  margin-top: 8px;
  max-width: 132px;
  max-height: 132px;
  border-radius: 8px;
  object-fit: cover;
  background: #eef2f8;
}

@media (max-width: 768px) {
  .history-window-backdrop {
    padding: 12px;
  }

  .history-window {
    width: calc(100vw - 24px);
    height: calc(100vh - 48px);
  }

  .history-window__bar {
    padding: 12px 14px 8px;
  }

  .history-window__tabs {
    padding: 0 14px;
    gap: 18px;
  }

  .history-window__body {
    padding: 4px 14px 10px;
  }
}
</style>
