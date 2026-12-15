<script setup lang="ts">
import type { AgentAuthorization } from '../../features/agent/types'
import AppDialog from '../ui/AppDialog.vue'
import AppButton from '../ui/AppButton.vue'

defineProps<{
  open: boolean
  authorizations: AgentAuthorization[]
}>()

const emit = defineEmits<{
  close: []
}>()

function grantText(auth: AgentAuthorization): string {
  if (auth.source === 'unsupported' || auth.source === 'unavailable') {
    return '服务未返回授权 · 未授权'
  }
  return auth.granted ? '已授权（演示）' : '未授权'
}
</script>

<template>
  <AppDialog :open="open" title="偏好与授权" @close="emit('close')">
    <p class="lead">单次读取与长期记忆分开管理。服务未返回时不得显示为已授权。</p>
    <ul class="auth-list" data-testid="agent-auth-list">
      <li v-for="auth in authorizations" :key="auth.scope">
        <div>
          <strong>{{ auth.label }}</strong>
          <p>{{ auth.scope }}</p>
        </div>
        <span :class="{ on: auth.granted && auth.source === 'fixture' }">{{ grantText(auth) }}</span>
      </li>
    </ul>
    <template #footer>
      <AppButton variant="secondary" @click="emit('close')">关闭</AppButton>
    </template>
  </AppDialog>
</template>

<style scoped>
.lead {
  margin: 0 0 12px;
  color: var(--ds-color-muted);
  font-size: 13px;
}
.auth-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.auth-list li {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 12px;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
}
.auth-list p {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--ds-color-muted);
}
.auth-list span {
  font-size: 12px;
  color: var(--ds-color-muted);
  white-space: nowrap;
}
.auth-list span.on {
  color: var(--ds-color-success);
}
</style>
