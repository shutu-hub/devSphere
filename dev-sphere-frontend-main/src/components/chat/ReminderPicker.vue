<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'

type Preset = '1h' | '3h' | 'tomorrow9' | 'custom'

const props = defineProps<{
  open: boolean
  /** Existing pending reminder id — shows the cancel action instead. */
  reminderId?: string | null
  reminderLabel?: string | null
  submitting?: boolean
}>()

const emit = defineEmits<{
  close: []
  submit: [remindAtIso: string]
  cancel: [reminderId: string]
}>()

const preset = ref<Preset>('1h')
const customValue = ref('')
const error = ref<string | null>(null)

const PRESETS: Array<{ id: Preset; label: string }> = [
  { id: '1h', label: '1 小时后' },
  { id: '3h', label: '3 小时后' },
  { id: 'tomorrow9', label: '明天 9 点' },
  { id: 'custom', label: '自定义' }
]

const hasReminder = computed(() => Boolean(props.reminderId))

watch(
  () => props.open,
  (open) => {
    if (!open) return
    preset.value = '1h'
    customValue.value = ''
    error.value = null
  }
)

function resolveRemindAt(): string | null {
  const now = new Date()
  switch (preset.value) {
    case '1h':
      return new Date(now.getTime() + 60 * 60 * 1000).toISOString()
    case '3h':
      return new Date(now.getTime() + 3 * 60 * 60 * 1000).toISOString()
    case 'tomorrow9': {
      const target = new Date(now)
      target.setDate(target.getDate() + 1)
      target.setHours(9, 0, 0, 0)
      return target.toISOString()
    }
    case 'custom': {
      if (!customValue.value) return null
      const parsed = new Date(customValue.value)
      if (Number.isNaN(parsed.getTime())) return null
      return parsed.toISOString()
    }
  }
}

function onSubmit(): void {
  const iso = resolveRemindAt()
  if (!iso) {
    error.value = '提醒时间无效'
    return
  }
  if (new Date(iso).getTime() <= Date.now()) {
    error.value = '提醒时间需晚于当前时间'
    return
  }
  emit('submit', iso)
}

function onCancel(): void {
  if (props.reminderId) emit('cancel', props.reminderId)
}
</script>

<template>
  <AppDialog :open="open" title="提醒" @close="emit('close')">
    <p v-if="hasReminder" class="reminder-current">
      已设置提醒：{{ reminderLabel || '待触发' }}
    </p>

    <template v-else>
      <div class="reminder-presets">
        <button
          v-for="item in PRESETS"
          :key="item.id"
          type="button"
          class="reminder-preset"
          :class="{ 'is-active': preset === item.id }"
          @click="preset = item.id"
        >
          {{ item.label }}
        </button>
      </div>
      <input
        v-if="preset === 'custom'"
        v-model="customValue"
        class="reminder-input"
        type="datetime-local"
        aria-label="提醒时间"
      />
      <p v-if="error" class="reminder-error">{{ error }}</p>
    </template>

    <template #footer>
      <div class="reminder-actions">
        <AppButton variant="secondary" @click="emit('close')">取消</AppButton>
        <AppButton
          v-if="hasReminder"
          variant="danger"
          :loading="submitting"
          @click="onCancel"
        >
          取消提醒
        </AppButton>
        <AppButton v-else :loading="submitting" @click="onSubmit">确定</AppButton>
      </div>
    </template>
  </AppDialog>
</template>

<style scoped>
.reminder-current {
  margin: 0 0 8px;
  font-size: 13px;
  color: #1f2329;
}

.reminder-presets {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.reminder-preset {
  padding: 7px 12px;
  border: 1px solid #e3e5e8;
  border-radius: 8px;
  background: #fff;
  color: #4d545d;
  font-size: 13px;
  cursor: pointer;
}

.reminder-preset.is-active {
  border-color: var(--ds-chat-accent, #10ad76);
  background: var(--ds-chat-accent-soft, #e4f7ee);
  color: var(--ds-chat-accent-strong, #0c9665);
  font-weight: 600;
}

.reminder-input {
  margin-top: 12px;
  width: 100%;
  padding: 8px 10px;
  border: 1px solid #e3e5e8;
  border-radius: 8px;
  font-size: 13px;
}

.reminder-error {
  margin: 8px 0 0;
  color: #c0392b;
  font-size: 12px;
}

.reminder-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
