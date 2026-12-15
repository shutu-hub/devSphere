<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useConversationStore } from '../../stores/conversationStore'
import AppAvatar from '../ui/AppAvatar.vue'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'

const MAX_TARGETS = 10

const props = defineProps<{
  open: boolean
  sourceRoomId: string | null
  messageCount: number
  submitting?: boolean
}>()

const emit = defineEmits<{
  close: []
  submit: [roomIds: string[]]
}>()

const conversations = useConversationStore()
const selected = ref<string[]>([])
const error = ref<string | null>(null)

const targets = computed(() =>
  conversations.items.filter((item) => item.id !== props.sourceRoomId)
)

watch(
  () => props.open,
  (open) => {
    if (!open) return
    selected.value = []
    error.value = null
  }
)

function toggle(roomId: string): void {
  if (selected.value.includes(roomId)) {
    selected.value = selected.value.filter((id) => id !== roomId)
    error.value = null
    return
  }
  if (selected.value.length >= MAX_TARGETS) {
    error.value = `最多选择 ${MAX_TARGETS} 个会话`
    return
  }
  selected.value = [...selected.value, roomId]
}

function onSubmit(): void {
  if (!selected.value.length) {
    error.value = '请选择转发目标'
    return
  }
  emit('submit', [...selected.value])
}
</script>

<template>
  <AppDialog :open="open" title="转发消息" @close="emit('close')">
    <p class="forward-hint">已选 {{ messageCount }} 条消息，选择目标会话（最多 {{ MAX_TARGETS }} 个）</p>
    <ul v-if="targets.length" class="forward-list">
      <li v-for="item in targets" :key="item.id">
        <label class="forward-item" :class="{ checked: selected.includes(item.id) }">
          <input
            type="checkbox"
            :checked="selected.includes(item.id)"
            @change="toggle(item.id)"
          />
          <AppAvatar :name="item.name" :src="item.avatar" :size="32" round />
          <span class="forward-item__name">{{ item.name }}</span>
        </label>
      </li>
    </ul>
    <p v-else class="forward-empty">暂无可转发的会话</p>
    <p v-if="error" class="forward-error">{{ error }}</p>

    <template #footer>
      <div class="forward-actions">
        <AppButton variant="secondary" @click="emit('close')">取消</AppButton>
        <AppButton :loading="submitting" :disabled="!selected.length" @click="onSubmit">
          转发
        </AppButton>
      </div>
    </template>
  </AppDialog>
</template>

<style scoped>
.forward-hint {
  margin: 0 0 10px;
  font-size: 12px;
  color: #8a9099;
}

.forward-list {
  list-style: none;
  margin: 0;
  padding: 0;
  max-height: 320px;
  overflow-y: auto;
}

.forward-item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px;
  border-radius: 8px;
  cursor: pointer;
}

.forward-item:hover,
.forward-item.checked {
  background: var(--ds-chat-accent-soft, #e4f7ee);
}

.forward-item__name {
  font-size: 14px;
  color: #1f2329;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.forward-empty {
  margin: 0;
  padding: 24px 0;
  text-align: center;
  color: #8a9099;
  font-size: 13px;
}

.forward-error {
  margin: 8px 0 0;
  color: #c0392b;
  font-size: 12px;
}

.forward-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
