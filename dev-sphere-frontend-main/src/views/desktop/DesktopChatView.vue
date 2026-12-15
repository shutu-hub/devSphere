<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import ChatList from '../../components/chat/ConversationList.vue'
import ChatBox from '../../components/chat/DesktopChatBox.vue'
import ChatInfoPanel from '../../components/chat/ChatInfoPanel.vue'
import AddContactDialog from '../../components/contacts/AddContactDialog.vue'
import CreateGroupDialog from '../../components/contacts/CreateGroupDialog.vue'
import { startImRuntime, stopImRuntime } from '../../features/im/imRuntime'
import { useContactStore } from '../../stores/contactStore'
import { useConversationStore } from '../../stores/conversationStore'
import { useSessionStore } from '../../stores/sessionStore'

const route = useRoute()
const router = useRouter()
const conversations = useConversationStore()
const contacts = useContactStore()
const session = useSessionStore()

const showAddContact = ref(false)
const showCreateGroup = ref(false)

const roomId = computed(() => {
  const raw = route.params.roomId
  return typeof raw === 'string' && raw.length > 0 ? raw : null
})

/** Detail panel is opt-in; the chat gets the full width by default. */
const infoOpen = ref(false)
const isNarrow = ref(false)
const isCompact = ref(false)
/** Compact viewports show either the list or the conversation, never both. */
const pane = ref<'list' | 'chat'>('list')

/* ---------------------------------------------------------------------------
 * Resizable conversation list: the splitter drags the first grid track and the
 * width is remembered across launches.
 * ------------------------------------------------------------------------- */
const LIST_MIN = 220
const LIST_MAX = 480
const LIST_DEFAULT = 336
const LIST_STORAGE_KEY = 'ds.chat.listWidth'

function readStoredListWidth(): number {
  try {
    const raw = localStorage.getItem(LIST_STORAGE_KEY)
    const value = raw == null ? Number.NaN : Number(raw)
    return Number.isFinite(value) ? value : LIST_DEFAULT
  } catch {
    return LIST_DEFAULT
  }
}

const listWidth = ref(readStoredListWidth())
const resizing = ref(false)
let dragStartX = 0
let dragStartWidth = 0

/** Keep enough room for the conversation pane. */
function maxListWidth(): number {
  return Math.max(LIST_MIN, Math.min(LIST_MAX, window.innerWidth - 380))
}

function clampListWidth(value: number): number {
  return Math.min(Math.max(value, LIST_MIN), maxListWidth())
}

function persistListWidth(): void {
  try {
    localStorage.setItem(LIST_STORAGE_KEY, String(Math.round(listWidth.value)))
  } catch {
    // Storage may be unavailable — the width still applies for this session.
  }
}

function resetListWidth(): void {
  listWidth.value = clampListWidth(LIST_DEFAULT)
  persistListWidth()
}

function onSplitterDown(event: PointerEvent): void {
  if (event.button !== 0) return
  resizing.value = true
  dragStartX = event.clientX
  dragStartWidth = listWidth.value
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
  event.preventDefault()
}

function onSplitterMove(event: PointerEvent): void {
  if (!resizing.value) return
  listWidth.value = clampListWidth(dragStartWidth + (event.clientX - dragStartX))
}

function onSplitterUp(event: PointerEvent): void {
  if (!resizing.value) return
  resizing.value = false
  const el = event.currentTarget as HTMLElement
  if (el.hasPointerCapture(event.pointerId)) el.releasePointerCapture(event.pointerId)
  persistListWidth()
}

function onSplitterKeydown(event: KeyboardEvent): void {
  const step = event.shiftKey ? 32 : 12
  if (event.key === 'ArrowLeft') listWidth.value = clampListWidth(listWidth.value - step)
  else if (event.key === 'ArrowRight') listWidth.value = clampListWidth(listWidth.value + step)
  else if (event.key === 'Home') resetListWidth()
  else return
  event.preventDefault()
  persistListWidth()
}

watch(resizing, (active) => {
  document.body.style.userSelect = active ? 'none' : ''
  document.body.style.cursor = active ? 'col-resize' : ''
})

const listStyle = computed(() => ({ '--ds-chat-list-width': `${Math.round(listWidth.value)}px` }))

function syncViewport(): void {
  const width = window.innerWidth
  isNarrow.value = width <= 1280
  isCompact.value = width <= 768
  listWidth.value = clampListWidth(listWidth.value)
}

watch(
  roomId,
  (id) => {
    conversations.setActiveRoom(id)
    if (!id) pane.value = 'list'
  },
  { immediate: true }
)

watch(
  () => session.snapshot.status,
  async (status) => {
    if (status === 'authenticated') await startImRuntime()
    else await stopImRuntime()
  },
  { immediate: true }
)

onMounted(async () => {
  syncViewport()
  window.addEventListener('resize', syncViewport)
  if (!conversations.items.length && session.snapshot.status === 'authenticated') {
    await conversations.loadConversations()
  }
  if (!roomId.value && conversations.sorted[0]) {
    await router.replace({ name: 'chat', params: { roomId: conversations.sorted[0].id } })
  }
})

onUnmounted(() => {
  window.removeEventListener('resize', syncViewport)
  resizing.value = false
  document.body.style.userSelect = ''
  document.body.style.cursor = ''
})

function onSelectRoom(id: string): void {
  pane.value = 'chat'
  if (id === roomId.value) return
  void router.push({ name: 'chat', params: { roomId: id } })
}

function backToList(): void {
  pane.value = 'list'
}

function toggleInfo(): void {
  infoOpen.value = !infoOpen.value
}

function closeInfo(): void {
  infoOpen.value = false
}

function openAddContact(): void {
  showAddContact.value = true
}

function openCreateGroup(): void {
  showCreateGroup.value = true
  // The group picker renders the friend list, which may not be loaded when
  // the user opens it directly from the chat module.
  if (!contacts.contacts.length) void contacts.loadContacts().catch(() => undefined)
}
</script>

<template>
  <section
    class="chat-view"
    data-page="im-v5"
    :class="{
      'info-collapsed': !infoOpen,
      'is-narrow': isNarrow,
      'is-compact': isCompact,
      'is-resizing': resizing,
      'pane-list': pane === 'list',
      'pane-chat': pane === 'chat'
    }"
    :style="listStyle"
  >
    <ChatList
      class="chat-view__list"
      :active-room-id="roomId"
      @select="onSelectRoom"
      @add-friend="openAddContact"
      @create-group="openCreateGroup"
    />
    <div
      v-if="!isCompact"
      class="chat-view__splitter"
      role="separator"
      aria-orientation="vertical"
      aria-label="调整会话列表宽度"
      :aria-valuenow="Math.round(listWidth)"
      :aria-valuemin="LIST_MIN"
      :aria-valuemax="Math.round(maxListWidth())"
      :title="`拖动调整会话列表宽度（双击恢复默认 ${LIST_DEFAULT}px）`"
      tabindex="0"
      @pointerdown="onSplitterDown"
      @pointermove="onSplitterMove"
      @pointerup="onSplitterUp"
      @pointercancel="onSplitterUp"
      @dblclick="resetListWidth"
      @keydown="onSplitterKeydown"
    />
    <ChatBox
      class="chat-view__box"
      :room-id="roomId"
      :show-back="isCompact"
      @toggle-info="toggleInfo"
      @back="backToList"
    />

    <button
      v-if="infoOpen && isNarrow"
      type="button"
      class="chat-view__backdrop"
      aria-label="关闭会话详情"
      @click="closeInfo"
    />

    <ChatInfoPanel
      v-if="infoOpen"
      class="chat-view__info"
      :room-id="roomId"
      @close="closeInfo"
    />

    <AddContactDialog :open="showAddContact" @close="showAddContact = false" />
    <CreateGroupDialog :open="showCreateGroup" @close="showCreateGroup = false" />
  </section>
</template>

<style scoped>
.chat-view {
  position: relative;
  display: grid;
  grid-template-columns: var(--ds-chat-list-width, 336px) minmax(0, 1fr);
  height: 100%;
  min-height: 0;
  min-width: 0;
  background: var(--ds-chat-list-bg);
  overflow: hidden;
}

.chat-view:not(.info-collapsed) {
  grid-template-columns:
    var(--ds-chat-list-width, 336px)
    minmax(0, 1fr)
    var(--ds-chat-info-width, 320px);
}

.chat-view__list,
.chat-view__box,
.chat-view__info {
  min-height: 0;
  min-width: 0;
  height: 100%;
}

/* Drag handle sitting on the list/chat boundary. */
.chat-view__splitter {
  position: absolute;
  top: 0;
  bottom: 0;
  left: var(--ds-chat-list-width, 336px);
  width: 9px;
  margin-left: -4px;
  z-index: 18;
  padding: 0;
  border: 0;
  background: transparent;
  cursor: col-resize;
  touch-action: none;
}

.chat-view__splitter::after {
  content: '';
  position: absolute;
  top: 0;
  bottom: 0;
  left: 50%;
  width: 1px;
  transform: translateX(-50%);
  background: transparent;
  transition: background-color 0.12s ease, width 0.12s ease;
}

.chat-view__splitter:hover::after,
.chat-view__splitter:focus-visible::after,
.chat-view.is-resizing .chat-view__splitter::after {
  width: 2px;
  background: var(--ds-chat-accent, #10ad76);
}

.chat-view__splitter:focus-visible {
  outline: none;
}

.chat-view__backdrop {
  position: absolute;
  inset: 0;
  z-index: 19;
  border: 0;
  padding: 0;
  background: rgba(20, 26, 34, 0.18);
  cursor: default;
}

/* Medium: the detail panel overlays instead of squeezing the conversation. */
@media (max-width: 1280px) {
  .chat-view,
  .chat-view:not(.info-collapsed) {
    grid-template-columns: var(--ds-chat-list-width, 288px) minmax(0, 1fr);
  }

  .chat-view__info {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    width: min(340px, 92vw);
    z-index: 20;
    box-shadow: -10px 0 28px rgb(15 23 42 / 10%);
    background: #fff;
  }
}

/* Small: swap between conversation list and the active chat. */
@media (max-width: 768px) {
  .chat-view,
  .chat-view:not(.info-collapsed) {
    display: flex;
  }

  .chat-view__list,
  .chat-view__box {
    flex: 1 1 auto;
    width: 100%;
  }

  .chat-view.pane-list .chat-view__box {
    display: none;
  }

  .chat-view.pane-chat .chat-view__list {
    display: none;
  }

  .chat-view__info {
    width: min(320px, 100%);
    box-shadow: none;
  }
}
</style>
