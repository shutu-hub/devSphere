<script setup lang="ts">
import AppButton from '../ui/AppButton.vue'

const props = defineProps<{
  selectedCount: number
  totalCount: number
  maxCount: number
}>()

const emit = defineEmits<{
  'select-all': []
  delete: []
  forward: []
  favorite: []
  exit: []
}>()

const allSelected = () =>
  props.totalCount > 0 && props.selectedCount >= Math.min(props.totalCount, props.maxCount)
</script>

<template>
  <div class="selection-bar" role="toolbar" aria-label="消息多选">
    <span class="selection-bar__count">已选 {{ selectedCount }} 条</span>
    <div class="selection-bar__actions">
      <button
        type="button"
        class="selection-bar__link"
        :disabled="allSelected()"
        @click="emit('select-all')"
      >
        全选本屏
      </button>
      <AppButton variant="secondary" size="sm" @click="emit('favorite')">收藏</AppButton>
      <AppButton variant="secondary" size="sm" @click="emit('forward')">转发</AppButton>
      <AppButton variant="danger" size="sm" @click="emit('delete')">删除</AppButton>
      <AppButton variant="ghost" size="sm" @click="emit('exit')">退出</AppButton>
    </div>
  </div>
</template>

<style scoped>
.selection-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 14px;
  border-bottom: 1px solid var(--ds-chat-border, #e3e5e8);
  background: #f7f8fa;
}

.selection-bar__count {
  font-size: 13px;
  font-weight: 600;
  color: #1f2329;
}

.selection-bar__actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.selection-bar__link {
  border: 0;
  background: transparent;
  color: var(--ds-chat-accent, #10ad76);
  font-size: 13px;
  cursor: pointer;
  padding: 0 4px;
}

.selection-bar__link:disabled {
  color: #a2a8b1;
  cursor: not-allowed;
}
</style>
