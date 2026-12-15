<script setup lang="ts">
import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { ShellVariant } from '../../../shared/contracts'
import { getShellConfig } from '../../shell/variants'
import AppIcon from '../ui/AppIcon.vue'
import AppAvatar from '../ui/AppAvatar.vue'
import { useSessionStore } from '../../stores/sessionStore'
import { useUiStore } from '../../stores/uiStore'
import { useConversationStore } from '../../stores/conversationStore'
import { useImNotificationStore } from '../../stores/imNotificationStore'

const props = defineProps<{
  variant: ShellVariant
  agentLabel?: string
}>()

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const ui = useUiStore()
const conversations = useConversationStore()
const notices = useImNotificationStore()
const config = computed(() => getShellConfig(props.variant))

type NavIcon =
  | 'message'
  | 'contacts'
  | 'bell'
  | 'compass'
  | 'bot'
  | 'activity'
  | 'settings'

type NavItem = {
  key: string
  label: string
  to: string
  match: RegExp
  icon: NavIcon
  badge?: number
}

const primaryItems = computed<NavItem[]>(() => {
  const agentLabel = props.agentLabel ?? config.value.agentLabel
  return [
    {
      key: 'chat',
      label: '消息',
      to: '/chat',
      match: /^\/chat/,
      icon: 'message',
      badge: conversations.totalUnread
    },
    { key: 'contacts', label: '联系人', to: '/contacts', match: /^\/contacts/, icon: 'contacts' },
    {
      key: 'discover',
      label: '发现',
      to: '/discover',
      match: /^\/(discover|people|experiences)/,
      icon: 'compass'
    },
    { key: 'activities', label: '活动', to: '/activities', match: /^\/activities/, icon: 'activity' },
    { key: 'agent', label: agentLabel, to: '/agent', match: /^\/agent/, icon: 'bot' },
    {
      key: 'notifications',
      label: '通知',
      to: '/notifications',
      match: /^\/notifications/,
      icon: 'bell',
      badge: notices.unreadCount
    }
  ]
})

function isActive(match: RegExp): boolean {
  return match.test(route.path)
}

function go(to: string): void {
  // Already inside the chat module: keep the active room instead of pushing
  // `/chat` and dropping the selection.
  if (to === '/chat' && route.path.startsWith('/chat')) return
  if (route.path === to) return
  void router.push(to)
}

function badgeText(count: number): string {
  return count > 99 ? '99+' : String(count)
}

const selfName = computed(() => session.snapshot.user?.displayName?.trim() || '我')
const selfAvatar = computed(() => session.snapshot.user?.avatarUrl)
const online = computed(
  () => ui.connectionStatus === 'connected' || ui.connectionStatus === 'fixture'
)
const selfTitle = computed(() => `${selfName.value} · ${online.value ? '在线' : '离线'}（打开个人资料）`)
</script>

<template>
  <nav
    class="shell-nav"
    :class="[`variant-${variant}`]"
    aria-label="全局导航"
  >
    <button
      type="button"
      class="nav-self"
      :aria-label="selfTitle"
      :title="selfTitle"
      @click="go('/settings')"
    >
      <AppAvatar :name="selfName" :src="selfAvatar" :size="46" />
      <span class="nav-self__status" :class="{ online }" aria-hidden="true" />
    </button>

    <div class="nav-primary">
      <button
        v-for="item in primaryItems"
        :key="item.key"
        type="button"
        class="nav-item"
        :class="{ active: isActive(item.match) }"
        :aria-label="item.badge ? `${item.label}，${item.badge} 条未读` : item.label"
        :aria-current="isActive(item.match) ? 'page' : undefined"
        :title="item.label"
        @click="go(item.to)"
      >
        <AppIcon :name="item.icon" :size="24" />
        <span
          v-if="item.badge && item.badge > 0"
          class="nav-badge"
          aria-hidden="true"
        >{{ badgeText(item.badge) }}</span>
      </button>
    </div>

    <div class="nav-footer">
      <button
        type="button"
        class="nav-item"
        :class="{ active: isActive(/^\/settings/) }"
        aria-label="设置"
        title="设置"
        @click="go('/settings')"
      >
        <AppIcon name="settings" :size="24" />
      </button>
    </div>
  </nav>
</template>

<style scoped>
.shell-nav {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  width: var(--ds-nav-width, 88px);
  flex: 0 0 auto;
  padding: 14px 0 16px;
  border-right: 1px solid var(--ds-shell-border);
  background: var(--ds-nav-bg);
  min-height: 0;
}

.nav-self {
  position: relative;
  border: 0;
  background: transparent;
  padding: 0;
  margin-bottom: 8px;
  cursor: pointer;
  border-radius: 10px;
  flex-shrink: 0;
  transition: box-shadow 120ms ease;
}

.nav-self:hover {
  box-shadow: 0 0 0 2px var(--ds-nav-hover);
}

.nav-self:focus-visible {
  outline: 2px solid var(--ds-chat-accent, #10ad76);
  outline-offset: 3px;
}

.nav-self__status {
  position: absolute;
  right: -2px;
  bottom: -2px;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  border: 2px solid var(--ds-nav-bg);
  background: #b6bcc5;
}

.nav-self__status.online {
  background: var(--ds-chat-accent, #10ad76);
}

.nav-primary {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  width: 100%;
  flex: 1;
  min-height: 0;
}

.nav-footer {
  margin-top: auto;
  width: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
}

.nav-item {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  min-height: 48px;
  border: 0;
  border-radius: 12px;
  padding: 0;
  background: transparent;
  color: #5b6270;
  cursor: pointer;
  transition: background 120ms ease, color 120ms ease;
}

.nav-item:hover {
  background: var(--ds-nav-hover);
  color: #38404d;
}

/* Active module reads the chat accent, consistent with the other selected states. */
.nav-item.active {
  background: var(--ds-nav-active-bg);
  color: var(--ds-chat-accent-strong, #0c9665);
}

.nav-item:focus-visible {
  outline: 2px solid var(--ds-chat-accent, #10ad76);
  outline-offset: 2px;
}

/* Icons render as plain line art; the shared `.app-icon` chip background is
 * meant for inline glyphs elsewhere and must not leak into the rail. */
.shell-nav :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

.nav-badge {
  position: absolute;
  top: 5px;
  right: 4px;
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  border-radius: 9px;
  background: #f5222d;
  color: #fff;
  font-size: 11px;
  font-weight: 600;
  line-height: 18px;
  text-align: center;
  box-shadow: 0 0 0 2px var(--ds-nav-bg);
  pointer-events: none;
}

@media (max-width: 1024px) {
  .nav-item {
    width: 44px;
    height: 44px;
    min-height: 44px;
  }
}

@media (max-height: 720px) {
  .shell-nav {
    padding: 10px 0;
    gap: 6px;
  }

  .nav-self {
    margin-bottom: 2px;
  }

  .nav-primary,
  .nav-footer {
    gap: 4px;
  }
}
</style>
