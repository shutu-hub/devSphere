<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import type { MessageActionItem } from '../../features/im/messageActions'
import { groupMessageActionItems } from '../../features/im/messageActions'
import AppIcon from '../ui/AppIcon.vue'

const props = defineProps<{
  open: boolean
  mode: 'desktop' | 'sheet'
  items: MessageActionItem[]
  x: number
  y: number
  /** Chat window bounds — menu stays inside this rect. */
  boundary: { left: number; top: number; right: number; bottom: number } | null
  anchorRect?: { left: number; top: number; right: number; bottom: number; width: number; height: number } | null
}>()

const emit = defineEmits<{
  close: []
  select: [id: MessageActionItem['id']]
}>()

const MENU_WIDTH = 200
const ITEM_HEIGHT = 40
const PAD = 8

const menuRef = ref<HTMLElement | null>(null)
const activeIndex = ref(0)
const position = ref({ left: 0, top: 0 })

const groups = computed(() => groupMessageActionItems(props.items))
const flatItems = computed(() => props.items)

const menuHeight = computed(() => {
  const rows = flatItems.value.length
  const separators = Math.max(0, groups.value.length - 1)
  return rows * ITEM_HEIGHT + separators * 9 + 12
})

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max)
}

function computeDesktopPosition(): void {
  const boundary = props.boundary ?? {
    left: 0,
    top: 0,
    right: window.innerWidth,
    bottom: window.innerHeight
  }
  const width = MENU_WIDTH
  const height = menuHeight.value
  const anchor = props.anchorRect

  let left = props.x
  let top = props.y

  if (anchor) {
    // Prefer above the bubble; flip below near top edge.
    const spaceAbove = anchor.top - boundary.top
    const spaceBelow = boundary.bottom - anchor.bottom
    if (spaceAbove >= height + PAD || spaceAbove >= spaceBelow) {
      top = anchor.top - height - PAD
    } else {
      top = anchor.bottom + PAD
    }
    left = props.x || anchor.left
  }

  // Flip left when near the right edge (info panel / window).
  if (left + width > boundary.right - PAD) {
    left = (anchor?.right ?? props.x) - width
  }
  if (left < boundary.left + PAD) left = boundary.left + PAD

  const maxLeft = boundary.right - width - PAD
  const maxTop = boundary.bottom - height - PAD
  left = clamp(left, boundary.left + PAD, Math.max(boundary.left + PAD, maxLeft))
  top = clamp(top, boundary.top + PAD, Math.max(boundary.top + PAD, maxTop))

  position.value = { left, top }
}

function focusActive(): void {
  const buttons = menuRef.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')
  buttons?.[activeIndex.value]?.focus()
}

watch(
  () => [props.open, props.x, props.y, props.items, props.boundary, props.mode] as const,
  async ([open]) => {
    if (!open) return
    activeIndex.value = Math.max(
      0,
      flatItems.value.findIndex((item) => !item.disabled)
    )
    if (props.mode === 'desktop') computeDesktopPosition()
    await nextTick()
    focusActive()
  },
  { immediate: true }
)

function onSelect(item: MessageActionItem): void {
  if (item.disabled) {
    emit('select', item.id)
    return
  }
  emit('select', item.id)
}

function moveActive(delta: number): void {
  const list = flatItems.value
  if (!list.length) return
  let next = activeIndex.value
  for (let i = 0; i < list.length; i += 1) {
    next = (next + delta + list.length) % list.length
    if (!list[next]?.disabled) break
  }
  activeIndex.value = next
  focusActive()
}

function onKeydown(event: KeyboardEvent): void {
  if (!props.open) return
  if (event.key === 'Escape') {
    event.preventDefault()
    emit('close')
    return
  }
  if (event.key === 'ArrowDown') {
    event.preventDefault()
    moveActive(1)
  } else if (event.key === 'ArrowUp') {
    event.preventDefault()
    moveActive(-1)
  } else if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    const item = flatItems.value[activeIndex.value]
    if (item) onSelect(item)
  }
}

function onDocPointer(event: MouseEvent | TouchEvent): void {
  if (!props.open) return
  const target = event.target as Node | null
  if (menuRef.value?.contains(target)) return
  emit('close')
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  document.addEventListener('mousedown', onDocPointer)
  document.addEventListener('touchstart', onDocPointer, { passive: true })
})

onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown)
  document.removeEventListener('mousedown', onDocPointer)
  document.removeEventListener('touchstart', onDocPointer)
})
</script>

<template>
  <Teleport to="body">
    <div
      v-if="open && mode === 'sheet'"
      class="msg-action-sheet-backdrop"
      @click.self="emit('close')"
    >
      <div
        ref="menuRef"
        class="msg-action-sheet"
        role="menu"
        aria-label="消息操作"
        @click.stop
      >
        <div class="msg-action-sheet__handle" aria-hidden="true" />
        <template v-for="(group, gi) in groups" :key="gi">
          <div v-if="gi > 0" class="msg-action-sep" role="separator" />
          <button
            v-for="item in group"
            :key="item.id"
            type="button"
            role="menuitem"
            class="msg-action-item"
            :class="{
              danger: item.danger,
              disabled: item.disabled,
              active: flatItems.indexOf(item) === activeIndex
            }"
            :aria-disabled="item.disabled ? 'true' : undefined"
            :title="item.disabledReason || item.label"
            @click="onSelect(item)"
            @mouseenter="activeIndex = flatItems.indexOf(item)"
          >
            <AppIcon :name="item.icon" :size="16" />
            <span>{{ item.label }}</span>
          </button>
        </template>
      </div>
    </div>

    <div
      v-else-if="open && mode === 'desktop'"
      ref="menuRef"
      class="msg-action-menu"
      role="menu"
      aria-label="消息操作"
      :style="{ left: `${position.left}px`, top: `${position.top}px` }"
      @click.stop
      @contextmenu.prevent
    >
      <template v-for="(group, gi) in groups" :key="gi">
        <div v-if="gi > 0" class="msg-action-sep" role="separator" />
        <button
          v-for="item in group"
          :key="item.id"
          type="button"
          role="menuitem"
          class="msg-action-item"
          :class="{
            danger: item.danger,
            disabled: item.disabled,
            active: flatItems.indexOf(item) === activeIndex
          }"
          :aria-disabled="item.disabled ? 'true' : undefined"
          :title="item.disabledReason || item.label"
          @click="onSelect(item)"
          @mouseenter="activeIndex = flatItems.indexOf(item)"
        >
          <AppIcon :name="item.icon" :size="16" />
          <span>{{ item.label }}</span>
        </button>
      </template>
    </div>
  </Teleport>
</template>

<style scoped>
.msg-action-menu {
  position: fixed;
  z-index: 35;
  width: 200px;
  padding: 6px;
  border-radius: 10px;
  background: var(--ds-color-surface, #fff);
  border: 1px solid var(--ds-color-border);
  box-shadow: 0 8px 28px rgba(15, 23, 42, 0.12);
  animation: msg-action-in 140ms ease-out;
}

.msg-action-sheet-backdrop {
  position: fixed;
  inset: 0;
  z-index: 35;
  background: rgba(21, 37, 60, 0.4);
  display: flex;
  align-items: flex-end;
  animation: msg-action-fade 120ms ease-out;
}

.msg-action-sheet {
  width: 100%;
  max-height: min(70vh, 480px);
  overflow: auto;
  border-radius: 16px 16px 0 0;
  background: var(--ds-color-surface, #fff);
  padding: 8px 8px calc(12px + env(safe-area-inset-bottom, 0px));
  animation: msg-action-sheet-in 150ms ease-out;
}

.msg-action-sheet__handle {
  width: 36px;
  height: 4px;
  border-radius: 999px;
  background: var(--ds-color-border);
  margin: 4px auto 10px;
}

.msg-action-sep {
  height: 1px;
  background: var(--ds-color-border);
  margin: 4px 6px;
}

.msg-action-item {
  width: 100%;
  min-height: 40px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 0 12px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--ds-color-ink);
  font-size: 14px;
  text-align: left;
  cursor: pointer;
}

.msg-action-item :deep(.app-icon) {
  width: 16px;
  color: var(--ds-color-muted);
}

.msg-action-item:hover:not(:disabled),
.msg-action-item.active:not(:disabled) {
  background: var(--ds-chat-accent-soft, #e4f7ee);
  color: var(--ds-chat-accent-strong, #0c9665);
}

.msg-action-item:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: -2px;
}

.msg-action-item.danger {
  color: var(--ds-color-danger);
}

.msg-action-item.danger :deep(.app-icon) {
  color: var(--ds-color-danger);
}

.msg-action-item.disabled {
  color: var(--ds-color-muted);
  cursor: not-allowed;
  opacity: 0.55;
}

.msg-action-item.disabled :deep(.app-icon) {
  color: var(--ds-color-muted);
}

@keyframes msg-action-in {
  from {
    opacity: 0;
    transform: scale(0.96);
  }
  to {
    opacity: 1;
    transform: scale(1);
  }
}

@keyframes msg-action-fade {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

@keyframes msg-action-sheet-in {
  from {
    transform: translateY(12px);
    opacity: 0.85;
  }
  to {
    transform: translateY(0);
    opacity: 1;
  }
}

@media (prefers-reduced-motion: reduce) {
  .msg-action-menu,
  .msg-action-sheet-backdrop,
  .msg-action-sheet {
    animation: none;
  }
}
</style>
