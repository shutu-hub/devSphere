<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppIcon from '../ui/AppIcon.vue'
import AppAvatar from '../ui/AppAvatar.vue'
import AppButton from '../ui/AppButton.vue'
import ContactListItem from './ContactListItem.vue'
import { useContactStore } from '../../stores/contactStore'
import { useImNotificationStore } from '../../stores/imNotificationStore'
import type { ContactSortMode } from '../../features/contacts/types'

const contacts = useContactStore()
const notices = useImNotificationStore()

const sortOpen = ref(false)
const filterOpen = ref(false)
const sortBtn = ref<HTMLButtonElement | null>(null)

const sortLabel = computed(() =>
  contacts.effectiveSort === 'recent' ? '按最近联系' : '按姓名'
)

function toggleSortMenu(): void {
  filterOpen.value = false
  sortOpen.value = !sortOpen.value
}

function toggleFilterMenu(): void {
  sortOpen.value = false
  filterOpen.value = !filterOpen.value
}

function chooseSort(mode: ContactSortMode): void {
  contacts.setSortMode(mode)
  sortOpen.value = false
  sortBtn.value?.focus()
}

function onDocClick(event: MouseEvent): void {
  const target = event.target as Node | null
  const root = (event.currentTarget as Document | null) ?? document
  void root
  const panel = document.querySelector('.list-toolbar-menus')
  if (panel && target && panel.contains(target)) return
  if (sortBtn.value && target && sortBtn.value.contains(target)) return
  sortOpen.value = false
  filterOpen.value = false
}

function onKey(event: KeyboardEvent): void {
  if (event.key === 'Escape') {
    sortOpen.value = false
    filterOpen.value = false
  }
}

onMounted(() => {
  document.addEventListener('click', onDocClick)
  document.addEventListener('keydown', onKey)
})
onUnmounted(() => {
  document.removeEventListener('click', onDocClick)
  document.removeEventListener('keydown', onKey)
})

async function accept(id: string): Promise<void> {
  await notices.handle(id, 1)
}

async function reject(id: string): Promise<void> {
  await notices.handle(id, 2)
}
</script>

<template>
  <section class="list-panel" aria-label="联系人列表">
    <div class="list-toolbar">
      <h2>{{ contacts.categoryTitle }}</h2>
      <div class="toolbar-right list-toolbar-menus">
        <div class="menu-wrap">
          <button
            ref="sortBtn"
            type="button"
            class="toolbar-btn"
            :aria-expanded="sortOpen"
            aria-haspopup="menu"
            @click.stop="toggleSortMenu"
          >
            {{ sortLabel }}
            <AppIcon name="chevron-down" :size="14" />
          </button>
          <div v-if="sortOpen" class="menu" role="menu">
            <button
              type="button"
              role="menuitem"
              :disabled="!contacts.hasRecentTimestamps"
              @click="chooseSort('recent')"
            >
              按最近联系
            </button>
            <button type="button" role="menuitem" @click="chooseSort('name')">按姓名</button>
            <p v-if="contacts.recentSortDisabledReason" class="menu-hint">
              {{ contacts.recentSortDisabledReason }}
            </p>
          </div>
        </div>
        <div class="menu-wrap">
          <button
            type="button"
            class="toolbar-btn icon-only"
            :aria-expanded="filterOpen"
            aria-label="筛选"
            @click.stop="toggleFilterMenu"
          >
            <AppIcon name="filter" :size="16" />
          </button>
          <div v-if="filterOpen" class="menu filter-menu" role="menu">
            <button type="button" role="menuitem" @click="contacts.setCategory('friends'); filterOpen = false">
              全部好友
            </button>
            <button type="button" role="menuitem" @click="contacts.setCategory('starred'); filterOpen = false">
              仅特别关心
            </button>
            <button type="button" role="menuitem" @click="contacts.clearFilters(); filterOpen = false">
              清空筛选
            </button>
          </div>
        </div>
      </div>
    </div>

    <div class="list-scroll" role="listbox" aria-label="联系人">
      <template v-if="contacts.category === 'new'">
        <div
          v-for="n in notices.pendingFriendRequests"
          :key="n.id"
          class="request-row"
        >
          <AppAvatar :name="n.fromUserName || '申请'" :size="44" round />
          <div class="request-meta">
            <strong>{{ n.fromUserName || '未知用户' }}</strong>
            <span>{{ n.content || '请求添加你为好友' }}</span>
          </div>
          <div class="request-actions">
            <AppButton size="sm" variant="secondary" @click="reject(n.id)">拒绝</AppButton>
            <AppButton size="sm" @click="accept(n.id)">接受</AppButton>
          </div>
        </div>
        <div v-if="!notices.pendingFriendRequests.length" class="empty">
          <p>暂无新的好友申请</p>
        </div>
      </template>

      <template v-else-if="contacts.category === 'groups'">
        <button
          v-for="g in contacts.visibleGroups"
          :key="g.roomId"
          type="button"
          class="group-row"
          @click="$router.push({ name: 'chat', params: { roomId: g.roomId } })"
        >
          <AppAvatar :name="g.name" :src="g.avatar" :size="44" round />
          <span class="group-meta">
            <strong>{{ g.name }}</strong>
            <span v-if="g.memberCount">{{ g.memberCount }} 人</span>
          </span>
        </button>
        <div v-if="!contacts.visibleGroups.length" class="empty">
          <p>没有匹配的群聊</p>
          <AppButton v-if="contacts.searchQuery" size="sm" variant="secondary" @click="contacts.clearSearch()">
            清空搜索
          </AppButton>
        </div>
      </template>

      <template v-else>
        <template v-for="section in contacts.listSections" :key="section.key">
          <div v-if="section.label" class="section-label">{{ section.label }}</div>
          <ContactListItem
            v-for="item in section.items"
            :key="item.uid"
            :contact="item"
            :selected="contacts.selectedUid === item.uid"
            @select="contacts.selectContact"
          />
        </template>
        <div v-if="!contacts.visibleRows.length" class="empty">
          <p>没有匹配的联系人</p>
          <AppButton
            v-if="contacts.searchQuery || contacts.category !== 'friends'"
            size="sm"
            variant="secondary"
            @click="contacts.clearFilters()"
          >
            清空筛选
          </AppButton>
        </div>
      </template>
    </div>
  </section>
</template>

<style scoped>
.list-panel {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  flex: 1;
  background: #fff;
  border-right: 1px solid #eef1f5;
}

.list-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 16px 20px 10px;
  flex-shrink: 0;
}

.list-toolbar h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 650;
  color: var(--ds-color-ink);
}

.toolbar-right {
  display: flex;
  align-items: center;
  gap: 8px;
  position: relative;
}

.menu-wrap {
  position: relative;
}

.toolbar-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 0;
  background: transparent;
  color: #7d8592;
  font: inherit;
  font-size: 12.5px;
  cursor: pointer;
  border-radius: 7px;
  padding: 6px 8px;
  transition: background 110ms ease, color 110ms ease;
}

.toolbar-btn.icon-only {
  padding: 6px;
}

.toolbar-btn:hover {
  background: #f2f6fc;
  color: var(--ds-color-accent-strong);
}

.toolbar-btn:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: 1px;
}

.menu {
  position: absolute;
  right: 0;
  top: calc(100% + 4px);
  z-index: 20;
  min-width: 160px;
  padding: 6px;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  background: #fff;
  box-shadow: 0 8px 24px rgba(15, 23, 42, 0.08);
}

.menu button {
  display: block;
  width: 100%;
  border: 0;
  background: transparent;
  text-align: left;
  padding: 8px 10px;
  border-radius: 8px;
  font: inherit;
  font-size: 13px;
  cursor: pointer;
  color: var(--ds-color-ink);
}

.menu button:hover:not(:disabled) {
  background: #edf4ff;
}

.menu button:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.menu-hint {
  margin: 4px 8px 6px;
  font-size: 11px;
  color: var(--ds-color-muted);
  line-height: 1.4;
}

.list-scroll {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 2px 12px 16px;
  scrollbar-width: thin;
  scrollbar-color: #dde2e9 transparent;
}

.section-label {
  padding: 12px 10px 4px;
  font-size: 12px;
  font-weight: 600;
  color: #9aa3af;
  letter-spacing: 0.04em;
}

.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  padding: 48px 16px;
  color: var(--ds-color-muted);
  font-size: 14px;
}

.request-row,
.group-row {
  display: flex;
  align-items: center;
  gap: 12px;
  width: 100%;
  min-height: 60px;
  padding: 9px 12px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  text-align: left;
  cursor: pointer;
  color: inherit;
}

.request-row:hover,
.group-row:hover {
  background: #f5f8fc;
}

.request-meta,
.group-meta {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.request-meta strong,
.group-meta strong {
  font-size: 15px;
  font-weight: 600;
}

.request-meta span,
.group-meta span {
  font-size: 12.5px;
  color: #8b93a1;
}

.request-actions {
  display: flex;
  gap: 8px;
  flex-shrink: 0;
}

</style>
