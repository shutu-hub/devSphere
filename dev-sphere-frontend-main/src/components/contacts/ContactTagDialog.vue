<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'
import ContactTagMemberPicker from './ContactTagMemberPicker.vue'
import { useContactStore } from '../../stores/contactStore'
import { useContactPreferenceStore } from '../../stores/contactPreferenceStore'
import { useUiStore } from '../../stores/uiStore'

const props = defineProps<{
  open: boolean
  /** Existing tag id → edit mode; null/undefined → create mode. */
  tagId?: string | null
  /** Open with the delete button already armed (rail trash icon shortcut). */
  confirmDeleteOnOpen?: boolean
}>()

const emit = defineEmits<{
  close: []
  saved: [tagId: string]
  deleted: [tagId: string]
}>()

const contacts = useContactStore()
const prefs = useContactPreferenceStore()
const ui = useUiStore()

const draftName = ref('')
const draftMembers = ref<string[]>([])
const error = ref('')
const confirmDelete = ref(false)
const saving = ref(false)

const editing = computed(() => Boolean(props.tagId))
const dialogTitle = computed(() => (editing.value ? '编辑标签' : '新建标签'))

watch(
  [() => props.open, () => props.tagId],
  ([open]) => {
    if (!open) return
    prefs.ensureHydrated()
    const tag = props.tagId ? prefs.tagById(props.tagId) : undefined
    draftName.value = tag?.label ?? ''
    draftMembers.value = tag ? [...tag.memberIds] : []
    error.value = ''
    confirmDelete.value = Boolean(props.confirmDeleteOnOpen && props.tagId)
    saving.value = false
  }
)

/** Live duplicate-name hint; the store re-validates on save. */
const duplicateError = computed(() => {
  const label = draftName.value.trim().toLowerCase()
  if (!label) return ''
  const clash = prefs.tags.some(
    (t) => t.id !== props.tagId && t.label.toLowerCase() === label
  )
  return clash ? '已存在同名标签' : ''
})

const hint = computed(() => error.value || duplicateError.value)

function submit(): void {
  if (saving.value) return
  const label = draftName.value.trim()
  if (!label) {
    error.value = '标签名称不能为空'
    return
  }
  saving.value = true
  const result = contacts.saveTag({
    tagId: props.tagId ?? undefined,
    label,
    memberIds: draftMembers.value
  })
  saving.value = false
  if (!result.ok) {
    error.value = result.error
    return
  }
  ui.pushToast(editing.value ? '标签已更新' : '标签已创建', 'success')
  emit('saved', result.tag.id)
  emit('close')
}

function remove(): void {
  if (!props.tagId) return
  if (!confirmDelete.value) {
    confirmDelete.value = true
    return
  }
  contacts.removeTag(props.tagId)
  ui.pushToast('标签已删除', 'success')
  emit('deleted', props.tagId)
  emit('close')
}
</script>

<template>
  <AppDialog :open="open" :title="dialogTitle" @close="emit('close')">
    <div class="tag-form">
      <label class="field">
        <span class="field__label">标签名称</span>
        <input
          v-model="draftName"
          class="field__input"
          type="text"
          maxlength="12"
          placeholder="例如：同事、同学、摄影同好"
          @keydown.enter.prevent="submit"
        />
        <span v-if="hint" class="field__error">{{ hint }}</span>
        <span v-else class="field__hint">最多 12 个字 · 仅保存在本机</span>
      </label>

      <section class="members">
        <header class="members__head">
          <span class="members__title">加入标签的好友</span>
          <span class="members__count">已选 {{ draftMembers.length }} 人</span>
        </header>
        <ContactTagMemberPicker v-model="draftMembers" />
      </section>

      <p v-if="editing" class="delete-hint">删除标签只会移除分组，不会删除好友。</p>
    </div>

    <template #footer>
      <button
        v-if="editing"
        type="button"
        class="delete-btn"
        :class="{ confirming: confirmDelete }"
        @click="remove"
      >
        {{ confirmDelete ? '确认删除标签？' : '删除标签' }}
      </button>
      <span v-else class="footer-spacer" />
      <div class="footer-actions">
        <AppButton variant="secondary" @click="emit('close')">取消</AppButton>
        <AppButton :loading="saving" :disabled="Boolean(duplicateError)" @click="submit">
          保存
        </AppButton>
      </div>
    </template>
  </AppDialog>
</template>

<style scoped>
.tag-form {
  display: grid;
  gap: 16px;
  min-width: 0;
}

.field {
  display: grid;
  gap: 6px;
  min-width: 0;
}

.field__label,
.members__title {
  font-size: 12px;
  font-weight: 600;
  color: var(--ds-color-muted);
}

.field__input {
  height: 36px;
  padding: 0 11px;
  border: 1px solid var(--ds-color-border);
  border-radius: 8px;
  background: #fff;
  font-size: 13px;
  color: var(--ds-color-ink);
  outline: none;
  transition: border-color 140ms ease, box-shadow 140ms ease;
}

.field__input::placeholder {
  color: #a2a8b1;
}

.field__input:focus {
  border-color: var(--ds-color-accent);
  box-shadow: 0 0 0 3px rgb(54 123 232 / 12%);
}

.field__hint,
.field__error {
  font-size: 11.5px;
  color: #9aa1ab;
}

.field__error {
  color: var(--ds-color-danger);
}

.members {
  display: grid;
  gap: 8px;
  min-width: 0;
}

.members__head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}

.members__count {
  font-size: 11.5px;
  color: var(--ds-color-accent-strong);
}

.delete-hint {
  margin: -4px 0 0;
  font-size: 11.5px;
  line-height: 1.5;
  color: #9aa1ab;
}

.delete-btn {
  border: 0;
  background: transparent;
  padding: 4px 2px;
  font: inherit;
  font-size: 12.5px;
  color: var(--ds-color-danger);
  cursor: pointer;
}

.delete-btn.confirming {
  font-weight: 600;
  text-decoration: underline;
  text-underline-offset: 3px;
}

.footer-spacer {
  display: block;
}

.footer-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.footer-actions :deep(.app-button) {
  min-width: 72px;
}
</style>
