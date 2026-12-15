<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import ConversationItem from './ConversationItem.vue'
import AppState from '../ui/AppState.vue'
import AppIcon from '../ui/AppIcon.vue'
import { useConversationStore } from '../../stores/conversationStore'

defineProps<{
  activeRoomId: string | null
}>()

const emit = defineEmits<{
  select: [roomId: string]
  addFriend: []
  createGroup: []
}>()

const store = useConversationStore()

const empty = computed(
  () => !store.loading && store.sorted.length === 0 && !store.error
)

const awaitingCount = computed(
  () => store.items.filter((item) => Boolean(item.draft) || item.unreadNum > 0).length
)

/** Keep the "待回复" toggle visible while active so users can leave the filter. */
const showAwaiting = computed(
  () => awaitingCount.value > 0 || store.filter === 'pending'
)

function openPending(): void {
  store.filter = 'pending'
}

/** New-conversation menu: group chat and add-friend only. */
const addMenuOpen = ref(false)
const addWrap = ref<HTMLElement | null>(null)
const addButton = ref<HTMLButtonElement | null>(null)

function toggleAddMenu(): void {
  addMenuOpen.value = !addMenuOpen.value
}

function closeAddMenu(restoreFocus = false): void {
  if (!addMenuOpen.value) return
  addMenuOpen.value = false
  if (restoreFocus) addButton.value?.focus()
}

function chooseAdd(kind: 'friend' | 'group'): void {
  addMenuOpen.value = false
  if (kind === 'friend') emit('addFriend')
  else emit('createGroup')
}

function onDocumentClick(event: MouseEvent): void {
  if (!addMenuOpen.value) return
  const root = addWrap.value
  if (root && event.target instanceof Node && root.contains(event.target)) return
  closeAddMenu()
}

function onDocumentKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && addMenuOpen.value) {
    event.preventDefault()
    closeAddMenu(true)
  }
}

onMounted(() => {
  document.addEventListener('click', onDocumentClick)
  document.addEventListener('keydown', onDocumentKeydown)
})

onUnmounted(() => {
  document.removeEventListener('click', onDocumentClick)
  document.removeEventListener('keydown', onDocumentKeydown)
})
</script>

<template>
  <aside class="chat-list">
    <header class="chat-list__toolbar">
      <div class="chat-list__search-row">
        <label class="chat-list__search-wrap">
          <AppIcon name="search" :size="16" />
          <input
            v-model="store.searchQuery"
            class="chat-list__search"
            type="search"
            placeholder="搜索"
            aria-label="搜索会话"
          />
        </label>
        <div ref="addWrap" class="chat-list__add-wrap">
          <button
            ref="addButton"
            type="button"
            class="chat-list__add"
            aria-label="新建会话"
            aria-haspopup="menu"
            :aria-expanded="addMenuOpen"
            title="新建会话"
            @click.stop="toggleAddMenu"
          >
            <AppIcon name="plus" :size="18" />
          </button>

          <Transition name="add-menu">
            <div
              v-if="addMenuOpen"
              class="chat-list__menu"
              role="menu"
              aria-label="新建会话"
              @click.stop
            >
              <button type="button" role="menuitem" @click="chooseAdd('group')">
                <AppIcon name="users" :size="21" />
                <span>发起群聊</span>
              </button>
              <button type="button" role="menuitem" @click="chooseAdd('friend')">
                <AppIcon name="user-plus" :size="21" />
                <span>添加朋友</span>
              </button>
            </div>
          </Transition>
        </div>
      </div>
      <div class="chat-list__filters" role="tablist" aria-label="会话筛选">
        <button
          type="button"
          role="tab"
          :aria-selected="store.filter === 'all'"
          :class="{ active: store.filter === 'all' }"
          @click="store.filter = 'all'"
        >
          全部
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="store.filter === 'unread'"
          :class="{ active: store.filter === 'unread' }"
          @click="store.filter = 'unread'"
        >
          未读
        </button>
        <button
          v-if="showAwaiting"
          type="button"
          role="tab"
          class="chat-list__awaiting"
          :class="{ active: store.filter === 'pending' }"
          :aria-selected="store.filter === 'pending'"
          @click="openPending"
        >
          待回复
          <span class="chat-list__awaiting-count">{{ awaitingCount }}</span>
        </button>
      </div>
    </header>

    <AppState
      v-if="store.loading && !store.items.length"
      status="loading"
      title="加载会话"
    />
    <AppState
      v-else-if="store.error"
      status="error"
      title="会话加载失败"
      :description="store.error"
      @retry="store.loadConversations()"
    />
    <AppState
      v-else-if="empty"
      status="empty"
      title="暂无会话"
      description="登录后会显示私聊与群聊列表"
    />
    <ul v-else class="chat-list__items" role="list">
      <ConversationItem
        v-for="item in store.sorted"
        :key="item.id"
        :conversation="item"
        :active="item.id === activeRoomId"
        @select="emit('select', $event)"
      />
    </ul>
  </aside>
</template>

<style scoped>
.chat-list {
  display: flex;
  flex-direction: column;
  border-right: 1px solid var(--ds-chat-border);
  background: var(--ds-chat-list-bg);
  min-height: 0;
  min-width: 0;
}

.chat-list__toolbar {
  padding: 12px 16px 8px;
  display: grid;
  gap: 8px;
  flex-shrink: 0;
}

.chat-list__search-row {
  display: flex;
  gap: 8px;
  align-items: center;
}

.chat-list__search-wrap {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 38px;
  padding: 0 10px;
  border: 1px solid var(--ds-chat-border);
  border-radius: 8px;
  background: #fff;
  color: #a2a8b1;
}

.chat-list__search-wrap:focus-within {
  border-color: #bfe6d5;
  box-shadow: 0 0 0 3px rgba(16, 173, 118, 0.08);
}

.chat-list__search {
  flex: 1;
  min-width: 0;
  border: 0;
  outline: none;
  background: transparent;
  font-size: 13px;
  color: var(--ds-chat-text);
}

.chat-list__search::placeholder {
  color: #a2a8b1;
}

.chat-list__add-wrap {
  position: relative;
  flex-shrink: 0;
}

.chat-list__add {
  width: 38px;
  height: 38px;
  border: 1px solid var(--ds-chat-border);
  border-radius: 9px;
  background: #f7f8fa;
  color: #8b929c;
  display: grid;
  place-items: center;
  cursor: pointer;
  flex-shrink: 0;
  transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
}

.chat-list__add:hover,
.chat-list__add[aria-expanded='true'] {
  background: var(--ds-chat-accent-soft);
  border-color: #cfe9dd;
  color: var(--ds-chat-accent-strong);
}

.chat-list__add:focus-visible {
  outline: 2px solid var(--ds-chat-accent);
  outline-offset: 2px;
}

.chat-list__menu {
  position: absolute;
  top: calc(100% + 8px);
  right: 0;
  z-index: 30;
  width: 188px;
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  border: 1px solid var(--ds-chat-divider, #eef0f2);
  border-radius: 14px;
  background: #fff;
  box-shadow:
    0 18px 38px rgb(15 23 42 / 14%),
    0 2px 6px rgb(15 23 42 / 6%);
}

.chat-list__menu button {
  display: flex;
  align-items: center;
  gap: 13px;
  width: 100%;
  padding: 11px 12px;
  border: 0;
  border-radius: 10px;
  background: transparent;
  color: #3d444d;
  font: inherit;
  font-size: 15px;
  text-align: left;
  cursor: pointer;
  transition: background 110ms ease, color 110ms ease;
}

.chat-list__menu button:hover,
.chat-list__menu button:focus-visible {
  background: var(--ds-chat-accent);
  color: #fff;
  outline: none;
}

.chat-list__menu :deep(.app-icon) {
  color: currentColor;
}

.add-menu-enter-active,
.add-menu-leave-active {
  transition: opacity 120ms ease, transform 120ms ease;
}

.add-menu-enter-from,
.add-menu-leave-to {
  opacity: 0;
  transform: translateY(-4px) scale(0.98);
}

.chat-list__filters {
  display: flex;
  align-items: center;
  gap: 16px;
  min-height: 28px;
  padding: 0 2px;
}

.chat-list__filters button {
  position: relative;
  border: 0;
  background: transparent;
  color: #8a9099;
  padding: 4px 0 6px;
  cursor: pointer;
  font-size: 13px;
}

/* Selected filter reads the chat accent, matching the history-search window. */
.chat-list__filters button.active {
  color: var(--ds-chat-accent-strong, #0c9665);
  font-weight: 600;
}

.chat-list__filters button.active::after {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 2px;
  border-radius: 2px;
  background: var(--ds-chat-accent, #10ad76);
}

.chat-list__filters .chat-list__awaiting {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 8px;
  border-radius: 999px;
  background: #e9ebee;
  color: #6f7681;
  font-size: 12px;
}

.chat-list__filters .chat-list__awaiting.active {
  background: var(--ds-chat-accent-soft);
  color: var(--ds-chat-accent-strong);
}

.chat-list__filters .chat-list__awaiting::after {
  display: none;
}

.chat-list__awaiting-count {
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: 8px;
  background: rgba(0, 0, 0, 0.08);
  font-size: 11px;
  font-weight: 600;
  line-height: 16px;
  text-align: center;
}

.chat-list :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

.chat-list__items {
  list-style: none;
  margin: 0;
  padding: 4px 0 8px;
  overflow-y: auto;
  overflow-x: hidden;
  flex: 1;
  min-height: 0;
  scrollbar-width: thin;
  scrollbar-color: var(--ds-chat-track, #d3d7dd) transparent;
}

.chat-list__items::-webkit-scrollbar {
  width: 8px;
}

.chat-list__items::-webkit-scrollbar-thumb {
  background: var(--ds-chat-track, #d3d7dd);
  border-radius: 4px;
}

.chat-list__items::-webkit-scrollbar-track {
  background: transparent;
}

@media (max-width: 768px) {
  .chat-list__toolbar {
    padding: 12px 14px 8px;
  }
}
</style>
