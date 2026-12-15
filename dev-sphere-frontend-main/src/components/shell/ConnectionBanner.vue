<script setup lang="ts">
import { computed } from 'vue'
import type { ConnectionStatus } from '../../../shared/contracts'

const props = defineProps<{
  status: ConnectionStatus
}>()

/** Fixture uses compact titlebar chip instead of a full-height banner row. */
const visible = computed(() => props.status !== 'fixture' && props.status !== 'connected')

const text = computed(() => {
  switch (props.status) {
    case 'connecting':
      return '正在连接实时服务…'
    case 'offline':
      return '网络离线'
    case 'error':
      return '实时服务异常'
    case 'unsupported':
      return '实时服务未接入'
    default:
      return ''
  }
})
</script>

<template>
  <div
    v-if="visible"
    class="connection-banner"
    :data-status="status"
    role="status"
  >
    {{ text }}
  </div>
</template>
