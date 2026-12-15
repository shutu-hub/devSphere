<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import AppDialog from '../ui/AppDialog.vue'
import AppButton from '../ui/AppButton.vue'
import AppAvatar from '../ui/AppAvatar.vue'
import { useContactStore } from '../../stores/contactStore'
import { useGroupStore } from '../../stores/groupStore'
import { useConversationStore } from '../../stores/conversationStore'
import { useUiStore } from '../../stores/uiStore'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ close: [] }>()

const contacts = useContactStore()
const groups = useGroupStore()
const conversations = useConversationStore()
const ui = useUiStore()
const router = useRouter()

const groupName = ref('')
const memberQuery = ref('')
const selected = ref<string[]>([])
const submitting = ref(false)
const formError = ref<string | null>(null)

const filteredMembers = computed(() => {
  const q = memberQuery.value.trim().toLowerCase()
  return contacts.enrichedContacts.filter((c) => {
    if (!q) return true
    return c.name.toLowerCase().includes(q) || c.uid.toLowerCase().includes(q)
  })
})

watch(
  () => props.open,
  (open) => {
    if (open) {
      groupName.value = ''
      memberQuery.value = ''
      selected.value = []
      formError.value = null
      submitting.value = false
    }
  }
)

function toggle(uid: string): void {
  if (selected.value.includes(uid)) {
    selected.value = selected.value.filter((id) => id !== uid)
  } else {
    selected.value = [...selected.value, uid]
  }
}

async function submit(): Promise<void> {
  formError.value = null
  const name = groupName.value.trim()
  if (!name) {
    formError.value = '请填写群名称'
    return
  }
  if (selected.value.length < 1) {
    formError.value = '请至少选择一位联系人'
    return
  }
  if (submitting.value) return
  submitting.value = true
  try {
    const roomId = await groups.createGroup(name, selected.value)
    await conversations.loadConversations().catch(() => undefined)
    emit('close')
    ui.pushToast('群聊已创建', 'success')
    await router.push({ name: 'chat', params: { roomId } })
  } catch (err) {
    formError.value = err instanceof Error ? err.message : '创建失败，请重试'
  } finally {
    submitting.value = false
  }
}
</script>

<template>
  <AppDialog :open="open" title="发起群聊" @close="emit('close')">
    <div class="body">
      <label>
        群名称
        <input v-model="groupName" maxlength="30" placeholder="例如：周末街拍小队" />
      </label>

      <label>
        搜索联系人
        <input v-model="memberQuery" placeholder="姓名或 ID" />
      </label>

      <p class="selected-count">已选 {{ selected.length }} 人</p>

      <div class="member-list" role="listbox" aria-label="选择群成员">
        <button
          v-for="c in filteredMembers"
          :key="c.uid"
          type="button"
          class="member"
          role="option"
          :aria-selected="selected.includes(c.uid)"
          @click="toggle(c.uid)"
        >
          <span class="check" :class="{ on: selected.includes(c.uid) }" aria-hidden="true" />
          <AppAvatar :name="c.name" :src="c.avatar" :size="32" round />
          <span class="name">{{ c.name }}</span>
          <span class="uid">{{ c.uid }}</span>
        </button>
        <p v-if="!filteredMembers.length" class="empty">没有匹配的联系人</p>
      </div>

      <p v-if="formError" class="error">{{ formError }}</p>
    </div>

    <template #footer>
      <AppButton variant="secondary" size="sm" :disabled="submitting" @click="emit('close')">
        取消
      </AppButton>
      <AppButton size="sm" :loading="submitting" @click="submit">创建群聊</AppButton>
    </template>
  </AppDialog>
</template>

<style scoped>
.body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: min(440px, 72vw);
}

label {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: var(--ds-color-muted);
}

input {
  height: 36px;
  border: 1px solid var(--ds-color-border);
  border-radius: 8px;
  padding: 0 10px;
  font: inherit;
  color: var(--ds-color-ink);
}

.selected-count {
  margin: 0;
  font-size: 13px;
  color: var(--ds-color-ink);
  font-weight: 600;
}

.member-list {
  max-height: 260px;
  overflow: auto;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  padding: 6px;
}

.member {
  display: grid;
  grid-template-columns: 18px 32px minmax(0, 1fr) auto;
  align-items: center;
  gap: 10px;
  width: 100%;
  border: 0;
  background: transparent;
  border-radius: 8px;
  padding: 8px;
  cursor: pointer;
  text-align: left;
  font: inherit;
}

.member:hover {
  background: #f3f7ff;
}

.check {
  width: 16px;
  height: 16px;
  border-radius: 4px;
  border: 1.5px solid var(--ds-color-border);
}

.check.on {
  background: var(--ds-color-accent);
  border-color: var(--ds-color-accent);
  box-shadow: inset 0 0 0 2px #fff;
}

.name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14px;
}

.uid {
  font-size: 12px;
  color: var(--ds-color-muted);
}

.empty,
.error {
  margin: 8px;
  font-size: 13px;
}

.error {
  color: var(--ds-color-danger);
}
</style>
