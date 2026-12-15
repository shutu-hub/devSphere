<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import AppIcon from '../ui/AppIcon.vue'

withDefaults(
  defineProps<{
    title: string
    subtitle?: string
    /** Shown in compact viewports where the list and chat swap panes. */
    showBack?: boolean
    /** Call buttons stay disabled until a conversation is selected. */
    callDisabled?: boolean
  }>(),
  { subtitle: '', showBack: false, callDisabled: false }
)

const emit = defineEmits<{
  search: []
  more: []
  toggleInfo: []
  back: []
  call: [type: 'audio' | 'video']
}>()

const callMenuOpen = ref(false)
const callRootRef = ref<HTMLElement | null>(null)

function toggleCallMenu(): void {
  callMenuOpen.value = !callMenuOpen.value
}

function closeCallMenu(): void {
  callMenuOpen.value = false
}

function pickCall(type: 'audio' | 'video'): void {
  closeCallMenu()
  emit('call', type)
}

function onDocumentPointerDown(event: MouseEvent): void {
  if (!callMenuOpen.value) return
  const root = callRootRef.value
  if (root && event.target instanceof Node && root.contains(event.target)) return
  closeCallMenu()
}

function onDocumentKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') closeCallMenu()
}

onMounted(() => {
  document.addEventListener('mousedown', onDocumentPointerDown)
  document.addEventListener('keydown', onDocumentKeydown)
})

onBeforeUnmount(() => {
  document.removeEventListener('mousedown', onDocumentPointerDown)
  document.removeEventListener('keydown', onDocumentKeydown)
})
</script>

<template>
  <header class="chat-header">
    <button
      v-if="showBack"
      type="button"
      class="chat-header__back"
      aria-label="返回会话列表"
      title="返回会话列表"
      @click="emit('back')"
    >
      <AppIcon name="back" :size="20" />
    </button>
    <div class="chat-header__identity">
      <h2>{{ title }}</h2>
      <p v-if="subtitle">{{ subtitle }}</p>
    </div>
    <div class="chat-header__actions">
      <button type="button" aria-label="搜索消息" title="搜索消息" @click="emit('search')">
        <AppIcon name="search" :size="19" />
      </button>

      <!-- Call trigger: one icon, two choices in a dropdown. -->
      <div ref="callRootRef" class="chat-header__call">
        <button
          type="button"
          class="chat-header__call-trigger"
          :class="{ 'is-open': callMenuOpen }"
          aria-label="发起通话"
          aria-haspopup="menu"
          :aria-expanded="callMenuOpen"
          title="发起通话"
          :disabled="callDisabled"
          @click="toggleCallMenu"
        >
          <!-- Handset with a camera mark, matching the reference client. -->
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <g transform="translate(0.4 5) scale(0.76)">
              <path
                d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6A19.79 19.79 0 0 1 2.12 4.2 2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z"
                stroke="currentColor"
                stroke-width="2.1"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
            </g>
            <rect x="12.6" y="1.3" width="7" height="5.2" rx="1.3" stroke="currentColor" stroke-width="1.7" />
            <path d="M19.6 2.8l2.6-1.4v4l-2.6-1.4" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" />
          </svg>
        </button>

        <div v-if="callMenuOpen" class="call-menu" role="menu" aria-label="通话方式">
          <button type="button" role="menuitem" class="call-menu__item" @click="pickCall('audio')">
            <svg width="21" height="21" viewBox="0 0 24 24" fill="none" aria-hidden="true">
              <path
                d="M21.5 16.9v2.6a1.8 1.8 0 0 1-2 1.8 17.8 17.8 0 0 1-7.8-2.8 17.5 17.5 0 0 1-5.4-5.4A17.8 17.8 0 0 1 3.6 5.3a1.8 1.8 0 0 1 1.8-2h2.6a1.8 1.8 0 0 1 1.8 1.6 11.4 11.4 0 0 0 .6 2.5 1.8 1.8 0 0 1-.4 1.9L8.7 10.6a14.3 14.3 0 0 0 5.4 5.4l1.3-1.3a1.8 1.8 0 0 1 1.9-.4 11.4 11.4 0 0 0 2.5.6 1.8 1.8 0 0 1 1.7 1.8Z"
                stroke="currentColor"
                stroke-width="1.7"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
            </svg>
            <span>语音通话</span>
          </button>
          <button type="button" role="menuitem" class="call-menu__item" @click="pickCall('video')">
            <svg width="21" height="21" viewBox="0 0 24 24" fill="none" aria-hidden="true">
              <rect x="2" y="6.5" width="13" height="11" rx="2.4" stroke="currentColor" stroke-width="1.7" />
              <path d="M15 10.6l5.2-3.1v9l-5.2-3.1" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" />
            </svg>
            <span>视频通话</span>
          </button>
        </div>
      </div>

      <button type="button" aria-label="会话详情" title="会话详情" @click="emit('toggleInfo')">
        <AppIcon name="more" :size="19" />
      </button>
    </div>
  </header>
</template>

<style scoped>
.chat-header {
  display: flex;
  align-items: center;
  gap: 10px;
  height: var(--ds-chat-header-height, 68px);
  min-height: var(--ds-chat-header-height, 68px);
  padding: 0 16px 0 20px;
  border-bottom: 1px solid var(--ds-chat-border);
  background: var(--ds-chat-panel-bg);
  flex-shrink: 0;
  min-width: 0;
}

.chat-header__back {
  display: grid;
  place-items: center;
  width: 34px;
  height: 34px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: #4d545d;
  cursor: pointer;
  flex-shrink: 0;
}

.chat-header__back:hover {
  background: var(--ds-chat-hover, #eef1f3);
}

.chat-header__identity {
  min-width: 0;
  flex: 1;
}

h2 {
  margin: 0;
  font-size: 17px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--ds-chat-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

p {
  margin: 2px 0 0;
  color: var(--ds-chat-text-muted);
  font-size: 12px;
  line-height: 1.3;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.chat-header__actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

.chat-header__actions > button {
  width: 34px;
  height: 34px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: #4d545d;
  cursor: pointer;
  display: grid;
  place-items: center;
}

.chat-header__actions > button:hover:not(:disabled) {
  background: var(--ds-chat-hover, #eef1f3);
  color: #1f2329;
}

.chat-header__actions > button:disabled {
  color: #b6bcc5;
  cursor: not-allowed;
}

.chat-header__actions > button:focus-visible,
.chat-header__back:focus-visible,
.chat-header__call-trigger:focus-visible,
.call-menu__item:focus-visible {
  outline: 2px solid var(--ds-chat-accent);
  outline-offset: 2px;
}

/* Line icons only — no accent chips behind header actions. */
.chat-header :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

/* ---- call dropdown ---- */

.chat-header__call {
  position: relative;
}

.chat-header__call-trigger {
  width: 34px;
  height: 34px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: #4d545d;
  cursor: pointer;
  display: grid;
  place-items: center;
}

.chat-header__call-trigger:hover:not(:disabled),
.chat-header__call-trigger.is-open {
  background: var(--ds-chat-hover, #eef1f3);
  color: #1f2329;
}

.chat-header__call-trigger:disabled {
  color: #b6bcc5;
  cursor: not-allowed;
}

.call-menu {
  position: absolute;
  top: calc(100% + 10px);
  right: -6px;
  z-index: 60;
  min-width: 156px;
  padding: 6px;
  border-radius: 12px;
  background: #fff;
  border: 1px solid rgb(15 23 42 / 6%);
  box-shadow: 0 12px 32px rgb(15 23 42 / 14%), 0 2px 6px rgb(15 23 42 / 6%);
  animation: call-menu-in 0.12s ease-out;
}

@keyframes call-menu-in {
  from {
    opacity: 0;
    transform: translateY(-4px);
  }
  to {
    opacity: 1;
    transform: translateY(0);
  }
}

.call-menu__item {
  display: flex;
  align-items: center;
  gap: 14px;
  width: 100%;
  padding: 11px 14px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: #1f2329;
  font-size: 15px;
  line-height: 1.2;
  font-family: inherit;
  text-align: left;
  cursor: pointer;
}

.call-menu__item:hover {
  background: #f2f4f7;
}

.call-menu__item svg {
  flex-shrink: 0;
  color: #3f4650;
}
</style>
