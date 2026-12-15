<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import AppAvatar from '../ui/AppAvatar.vue'
import AppButton from '../ui/AppButton.vue'
import AppIcon from '../ui/AppIcon.vue'
import { useContactStore } from '../../stores/contactStore'
import { useUiStore } from '../../stores/uiStore'
import { contactPerson } from '../../services/socialService'

defineProps<{
  drawer?: boolean
}>()

const emit = defineEmits<{
  close: []
}>()

const contacts = useContactStore()
const ui = useUiStore()
const router = useRouter()
const moreOpen = ref(false)
const mutualOpen = ref(false)
const actionBusy = ref(false)
const actionMessage = ref<string | null>(null)

const contact = computed(() => contacts.selectedContact)

const metaLine = computed(() => {
  const c = contact.value
  if (!c) return ''
  const parts: string[] = []
  if (typeof c.age === 'number') parts.push(String(c.age))
  if (c.city) parts.push(c.city)
  return parts.join(' · ')
})

const mutualFriends = computed(() => {
  const ids = contact.value?.mutualFriendIds ?? []
  return ids
    .map((id) => contacts.enrichedContacts.find((c) => c.uid === id))
    .filter(Boolean)
})

/** Local tags first, then profile tags, deduped. */
const tagPills = computed(() => {
  const row = contact.value
  if (!row) return [] as { label: string; local: boolean }[]
  const seen = new Set<string>()
  const out: { label: string; local: boolean }[] = []
  for (const label of contacts.tagsOf(row.uid)) {
    if (seen.has(label)) continue
    seen.add(label)
    out.push({ label, local: true })
  }
  for (const label of row.tags ?? []) {
    if (seen.has(label)) continue
    seen.add(label)
    out.push({ label, local: false })
  }
  return out
})

/** Map free-form interest labels onto the small set of line icons we ship. */
function interestIcon(label: string): 'camera' | 'plane' | 'coffee' | 'book' | 'heart' {
  if (/摄影|街拍|胶片|相机/.test(label)) return 'camera'
  if (/旅行|漫步|出行|户外/.test(label)) return 'plane'
  if (/咖啡|茶/.test(label)) return 'coffee'
  if (/阅读|书|写作/.test(label)) return 'book'
  return 'heart'
}

async function sendMessage(): Promise<void> {
  const c = contact.value
  if (!c || actionBusy.value) return
  actionBusy.value = true
  actionMessage.value = null
  try {
    if (c.roomId) {
      await router.push({ name: 'chat', params: { roomId: c.roomId } })
      return
    }
    const access = await contactPerson(c.uid)
    if (access.status === 'available' && access.data.roomId) {
      await router.push({ name: 'chat', params: { roomId: access.data.roomId } })
      return
    }
    const reason =
      access.status === 'available'
        ? '无法打开会话'
        : access.status === 'fixture'
          ? '演示模式无法打开该会话'
          : access.reason || '已是好友，但会话尚未建立'
    actionMessage.value = reason
    ui.pushToast(reason, 'error')
  } finally {
    actionBusy.value = false
  }
}

function viewProfile(): void {
  const c = contact.value
  if (!c) return
  void router.push({ name: 'people', params: { userId: c.uid } })
}
</script>

<template>
  <aside
    class="detail-panel"
    :class="{ drawer }"
    aria-label="联系人详情"
  >
    <header v-if="drawer" class="drawer-bar">
      <button type="button" class="back-btn" @click="emit('close')">
        <AppIcon name="chevron-right" :size="16" class="back-icon" />
        返回列表
      </button>
    </header>

    <div v-if="!contact" class="empty-detail">
      <p>选择一位联系人查看资料</p>
    </div>

    <div v-else class="detail-scroll">
      <div class="more-row">
        <button type="button" class="more-link" @click="moreOpen = !moreOpen">
          更多资料
          <AppIcon name="chevron-right" :size="14" />
        </button>
      </div>

      <div class="identity">
        <AppAvatar :name="contact.name" :src="contact.avatar" :size="80" round />
        <h2>{{ contact.name }}</h2>
        <p v-if="metaLine" class="meta">{{ metaLine }}</p>
        <p v-if="contact.online === true" class="online"><span class="status-dot" />在线</p>
        <p v-else-if="contact.online === false" class="offline">离线</p>
        <p v-if="contact.bio" class="bio">{{ contact.bio }}</p>
      </div>

      <div v-if="moreOpen" class="more-block">
        <p><span>ID</span>{{ contact.uid }}</p>
        <p v-if="contact.groupName"><span>分组</span>{{ contact.groupName }}</p>
        <p v-if="!contact.bio && !contact.city" class="muted">暂无更多公开资料</p>
      </div>

      <div v-if="tagPills.length" class="pill-row">
        <span
          v-for="tag in tagPills"
          :key="tag.label"
          class="pill"
          :class="{ 'pill--local': tag.local }"
        >{{ tag.label }}</span>
      </div>

      <div class="actions">
        <AppButton class="action-btn" :loading="actionBusy" @click="sendMessage">
          <AppIcon name="message" :size="16" />
          发消息
        </AppButton>
        <AppButton class="action-btn" variant="secondary" @click="viewProfile">
          <AppIcon name="contacts" :size="16" />
          查看主页
        </AppButton>
      </div>
      <p v-if="actionMessage" class="action-msg">{{ actionMessage }}</p>

      <section v-if="contact.interests?.length" class="block">
        <h3>共同兴趣</h3>
        <div class="interest-row">
          <span v-for="item in contact.interests" :key="item" class="interest">
            <AppIcon :name="interestIcon(item)" :size="14" />
            {{ item }}
          </span>
        </div>
      </section>
      <section v-else-if="contacts.isFixture === false" class="block muted-block">
        <h3>共同兴趣</h3>
        <p>暂无共同兴趣数据</p>
      </section>

      <section v-if="mutualFriends.length" class="block">
        <div class="block-head">
          <h3>共同好友</h3>
          <button type="button" class="text-btn" @click="mutualOpen = !mutualOpen">
            {{ mutualOpen ? '收起' : '查看全部' }}
          </button>
        </div>
        <div class="mutual-row">
          <div class="avatar-stack">
            <AppAvatar
              v-for="f in (mutualOpen ? mutualFriends : mutualFriends.slice(0, 3))"
              :key="f!.uid"
              :name="f!.name"
              :src="f!.avatar"
              :size="28"
              round
            />
          </div>
          <span class="mutual-count">{{ mutualFriends.length }} 位共同好友</span>
        </div>
      </section>
      <section v-else class="block muted-block">
        <h3>共同好友</h3>
        <p>{{ contacts.isFixture ? '暂无共同好友' : '暂无共同好友数据' }}</p>
      </section>

      <section v-if="contact.interactions?.length" class="block">
        <h3>最近互动</h3>
        <ol class="timeline">
          <li v-for="item in contact.interactions" :key="item.id">
            <span class="dot" aria-hidden="true" />
            <div>
              <strong>{{ item.title }}</strong>
              <p v-if="item.quote">{{ item.quote }}</p>
            </div>
            <span class="date">{{ item.dateLabel }}</span>
          </li>
        </ol>
      </section>
      <section v-else class="block muted-block">
        <h3>最近互动</h3>
        <p>暂无互动记录</p>
      </section>
    </div>
  </aside>
</template>

<style scoped>
.detail-panel {
  display: flex;
  flex-direction: column;
  width: var(--ds-contacts-detail-width);
  flex-shrink: 0;
  min-height: 0;
  margin: 12px 16px 14px 12px;
  background: #fff;
  border: 1px solid var(--ds-color-border);
  border-radius: 12px;
  box-shadow: 0 1px 2px rgb(16 24 40 / 4%);
  overflow: hidden;
}

.detail-panel.drawer {
  position: absolute;
  inset: 0 0 0 auto;
  width: min(420px, 100%);
  margin: 0;
  z-index: 30;
  border: 0;
  border-left: 1px solid var(--ds-color-border);
  border-radius: 0;
  box-shadow: -8px 0 24px rgba(15, 23, 42, 0.08);
}

.drawer-bar {
  flex-shrink: 0;
  padding: 10px 12px;
  border-bottom: 1px solid var(--ds-color-border);
}

.back-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  font: inherit;
  cursor: pointer;
}

.back-icon {
  transform: rotate(180deg);
}

.empty-detail {
  display: grid;
  place-items: center;
  flex: 1;
  color: var(--ds-color-muted);
  font-size: 14px;
  padding: 24px;
}

.detail-scroll {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 14px 22px 26px;
  scrollbar-width: thin;
  scrollbar-color: #dde2e9 transparent;
}

.more-row {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 2px;
}

.more-link {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  border: 0;
  background: transparent;
  color: #8b93a1;
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.more-link:hover {
  color: var(--ds-color-accent-strong);
}

.identity {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 4px;
  padding: 2px 0 12px;
}

.identity h2 {
  margin: 10px 0 0;
  font-size: 20px;
  font-weight: 700;
  letter-spacing: -0.01em;
}

.meta {
  margin: 0;
  color: #7d8592;
  font-size: 12.5px;
}

.online,
.offline {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin: 1px 0 0;
  font-size: 12px;
}

.online {
  color: #12a26e;
}

.offline {
  color: #8b93a1;
}

.status-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: #12b76a;
}

.bio {
  margin: 8px 0 0;
  color: #7d8592;
  font-size: 13px;
  line-height: 1.55;
  max-width: 24em;
}

.more-block {
  margin-bottom: 12px;
  padding: 12px;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  background: #fafbfd;
  font-size: 13px;
}

.more-block p {
  margin: 0 0 6px;
  display: flex;
  gap: 10px;
}

.more-block span {
  color: var(--ds-color-muted);
  min-width: 3em;
}

.pill-row {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 6px;
  margin-bottom: 14px;
}

.pill {
  padding: 4px 9px;
  border-radius: 6px;
  background: #f1f3f6;
  color: #6f7682;
  font-size: 11.5px;
}

.pill--local {
  background: #edf4ff;
  color: var(--ds-color-accent-strong, #2766c9);
}

.actions {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
  margin: 14px 0 6px;
}

.detail-panel .action-btn {
  height: 38px;
  padding: 0 12px;
  border-radius: 8px;
  font-size: 13px;
  font-weight: 500;
}

.action-btn:focus-visible {
  outline: 2px solid var(--ds-color-accent);
  outline-offset: 2px;
}

.detail-panel :deep(.action-btn .app-icon) {
  background: transparent;
  color: currentColor;
}

.action-msg {
  margin: 0 0 12px;
  color: var(--ds-color-danger);
  font-size: 12px;
  text-align: center;
}

.block {
  margin-top: 20px;
}

.block h3 {
  margin: 0 0 10px;
  font-size: 13px;
  font-weight: 650;
  color: #3d444d;
}

.muted-block p,
.muted {
  margin: 0;
  color: #9aa3af;
  font-size: 12.5px;
  line-height: 1.5;
}

.block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.block-head h3 {
  margin: 0;
}

.text-btn {
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  font: inherit;
  font-size: 11.5px;
  cursor: pointer;
  padding: 0;
}

.interest-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.interest {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 6px 10px;
  border-radius: 8px;
  background: #f4f6f9;
  border: 0;
  color: #5f6672;
  font-size: 12.5px;
}

.interest :deep(.app-icon) {
  background: transparent;
  color: #6b7280;
}

.mutual-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.avatar-stack {
  display: flex;
  padding-left: 2px;
}

.avatar-stack :deep(.app-avatar) {
  box-shadow: 0 0 0 2px #fff;
}

.avatar-stack :deep(.app-avatar + .app-avatar) {
  margin-left: -8px;
}

.mutual-count {
  font-size: 12px;
  color: #8b93a1;
}

.timeline {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.timeline li {
  position: relative;
  display: grid;
  grid-template-columns: 12px minmax(0, 1fr) auto;
  align-items: start;
  gap: 9px;
}

.timeline li::before {
  content: '';
  position: absolute;
  left: 3.5px;
  top: 14px;
  bottom: -16px;
  width: 1px;
  background: #e9eef6;
}

.timeline li:last-child::before {
  display: none;
}

.timeline .dot {
  width: 8px;
  height: 8px;
  margin-top: 4px;
  border-radius: 50%;
  background: var(--ds-color-accent);
  box-shadow: 0 0 0 3px #eaf2ff;
}

.timeline .date {
  margin-top: 1px;
  font-size: 11px;
  color: #9aa3af;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}

.timeline strong {
  display: block;
  font-size: 13px;
  font-weight: 600;
  color: #3d444d;
}

.timeline p {
  margin: 4px 0 0;
  font-size: 12.5px;
  line-height: 1.5;
  color: #8b93a1;
}
</style>
