<script setup lang="ts">
import { ref, watch } from 'vue'
import AppDialog from '../ui/AppDialog.vue'
import AppButton from '../ui/AppButton.vue'
import AppAvatar from '../ui/AppAvatar.vue'
import { useContactStore } from '../../stores/contactStore'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ close: [] }>()

const contacts = useContactStore()
const query = ref('')
const remark = ref('你好，我想添加你为好友')
const searching = ref(false)

watch(
  () => props.open,
  (open) => {
    if (open) {
      query.value = ''
      remark.value = '你好，我想添加你为好友'
      contacts.searchResult = null
      contacts.searchError = null
      contacts.resetApplyState()
    }
  }
)

async function search(): Promise<void> {
  searching.value = true
  try {
    await contacts.searchAddable(query.value)
  } finally {
    searching.value = false
  }
}

async function apply(): Promise<void> {
  const hit = contacts.searchResult
  if (!hit || hit.type !== 2) return
  if (hit.friendTarget === 1) return
  if (contacts.applyStatus === 'sending' || contacts.applyStatus === 'sent') return
  await contacts.applyFriend(hit.uid, remark.value.trim() || undefined)
}

function onClose(): void {
  emit('close')
}
</script>

<template>
  <AppDialog :open="open" title="添加联系人" @close="onClose">
    <div class="body">
      <div class="row">
        <input
          v-model="query"
          placeholder="用户名或 ID"
          @keydown.enter.exact="search"
        />
        <AppButton size="sm" :loading="searching" @click="search">搜索</AppButton>
      </div>

      <p v-if="contacts.searchError" class="error">{{ contacts.searchError }}</p>

      <div v-else-if="contacts.searchResult" class="hit">
        <AppAvatar
          :name="contacts.searchResult.name || contacts.searchResult.uid"
          :src="contacts.searchResult.avatar"
          :size="48"
          round
        />
        <div class="hit-meta">
          <strong>{{ contacts.searchResult.name || contacts.searchResult.uid }}</strong>
          <span>ID {{ contacts.searchResult.uid }}</span>
          <span v-if="contacts.searchResult.type !== 2">群（请用加群流程）</span>
          <span v-else-if="contacts.searchResult.friendTarget === 1">已是好友</span>
          <span v-else-if="!contacts.searchResult.roomId">尚未建会话 · 可发送申请</span>
          <span v-else>已有会话 · 可发送申请</span>
        </div>
      </div>

      <label
        v-if="
          contacts.searchResult &&
          contacts.searchResult.type === 2 &&
          contacts.searchResult.friendTarget !== 1 &&
          contacts.applyStatus !== 'sent'
        "
        class="remark"
      >
        申请备注
        <input v-model="remark" maxlength="40" />
      </label>

      <p v-if="contacts.applyStatus === 'sent'" class="ok">好友申请已发送</p>
      <p v-if="contacts.applyError" class="error">{{ contacts.applyError }}</p>
    </div>

    <template #footer>
      <AppButton variant="secondary" size="sm" @click="onClose">关闭</AppButton>
      <AppButton
        v-if="
          contacts.searchResult &&
          contacts.searchResult.type === 2 &&
          contacts.searchResult.friendTarget !== 1 &&
          contacts.applyStatus !== 'sent'
        "
        size="sm"
        :loading="contacts.applyStatus === 'sending'"
        @click="apply"
      >
        发送申请
      </AppButton>
    </template>
  </AppDialog>
</template>

<style scoped>
.body {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: min(420px, 70vw);
}

.row {
  display: flex;
  gap: 8px;
}

.row input,
.remark input {
  flex: 1;
  min-width: 0;
  height: 36px;
  border: 1px solid var(--ds-color-border);
  border-radius: 8px;
  padding: 0 10px;
  font: inherit;
}

.hit {
  display: flex;
  gap: 12px;
  align-items: center;
  padding: 12px;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  background: #f8fafc;
}

.hit-meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-size: 13px;
  color: var(--ds-color-muted);
}

.hit-meta strong {
  color: var(--ds-color-ink);
  font-size: 15px;
}

.remark {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 13px;
  color: var(--ds-color-muted);
}

.error {
  margin: 0;
  color: var(--ds-color-danger);
  font-size: 13px;
}

.ok {
  margin: 0;
  color: var(--ds-color-success);
  font-size: 13px;
}
</style>
