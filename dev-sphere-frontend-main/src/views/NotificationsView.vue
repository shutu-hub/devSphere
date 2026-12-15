<script setup lang="ts">
import { onMounted } from 'vue'
import { useImNotificationStore } from '../stores/imNotificationStore'
import AppButton from '../components/ui/AppButton.vue'
import AppState from '../components/ui/AppState.vue'

const store = useImNotificationStore()

onMounted(() => {
  void store.fetchNotifications()
})
</script>

<template>
  <section class="notifications-view">
    <header>
      <h1>通知</h1>
      <p>未读 {{ store.unreadCount }} · 待处理好友申请 {{ store.pendingFriendRequests.length }}</p>
    </header>

    <AppState v-if="store.loading" status="loading" title="加载通知" />
    <AppState
      v-else-if="store.error"
      status="error"
      title="加载失败"
      :description="store.error"
      @retry="store.fetchNotifications()"
    />
    <AppState
      v-else-if="!store.items.length"
      status="empty"
      title="暂无通知"
    />
    <ul v-else>
      <li v-for="item in store.items" :key="item.id">
        <div>
          <strong>{{ item.title || item.fromUserName || '系统通知' }}</strong>
          <p>{{ item.content }}</p>
        </div>
        <div class="actions">
          <AppButton
            v-if="Number(item.readTarget) === 0"
            size="sm"
            variant="secondary"
            @click="store.markRead(item.id)"
          >
            标为已读
          </AppButton>
          <template v-if="item.noticeType === 3 && item.processResult === '0'">
            <AppButton size="sm" @click="store.handle(item.id, 1)">同意</AppButton>
            <AppButton size="sm" variant="danger" @click="store.handle(item.id, 2)">拒绝</AppButton>
          </template>
        </div>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.notifications-view {
  height: 100%;
  padding: 20px;
  overflow: auto;
  background: var(--ds-color-surface);
}

header h1 {
  margin: 0;
}

header p {
  margin: 4px 0 16px;
  color: var(--ds-color-muted);
}

ul {
  list-style: none;
  margin: 0;
  padding: 0;
}

li {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 0;
  border-bottom: 1px solid var(--ds-color-border);
}

p {
  margin: 4px 0 0;
  color: var(--ds-color-muted);
  font-size: 13px;
}

.actions {
  display: flex;
  gap: 6px;
  align-items: flex-start;
}
</style>
