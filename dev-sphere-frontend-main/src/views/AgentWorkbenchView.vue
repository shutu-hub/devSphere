<script setup lang="ts">
import { computed, onMounted, onUnmounted, watch } from 'vue'
import { useRoute, useRouter, onBeforeRouteLeave } from 'vue-router'
import AgentLayout from '../layouts/AgentLayout.vue'
import AgentSidebar from '../components/agent/AgentSidebar.vue'
import AgentConversation from '../components/agent/AgentConversation.vue'
import DraftPanel from '../components/agent/DraftPanel.vue'
import AgentSettingsPanel from '../components/agent/AgentSettingsPanel.vue'
import AppState from '../components/ui/AppState.vue'
import { getPlatform } from '../platform'
import { useAgentStore } from '../stores/agentStore'
import { useActivityStore } from '../stores/activityStore'

const route = useRoute()
const router = useRouter()
const agent = useAgentStore()
const activity = useActivityStore()
const platform = getPlatform()

const threadId = computed(() => {
  const raw = route.params.threadId
  return typeof raw === 'string' && raw.length ? raw : null
})

const createDisabledReason = computed(() => {
  if (platform.kind !== 'fixture') {
    return '创建共享活动服务尚未接入'
  }
  if (agent.activeDraft?.dirty) return '请先保存草案再创建活动'
  return null
})

watch(
  threadId,
  async (id) => {
    if (agent.bootStatus !== 'ready') return
    if (id && id !== agent.activeThreadId) {
      await agent.selectThread(id)
    }
  }
)

onMounted(async () => {
  await agent.bootstrap(threadId.value)
  if (agent.activeThreadId && agent.activeThreadId !== threadId.value) {
    await router.replace(`/agent/${agent.activeThreadId}`)
  }
})

onUnmounted(() => {
  agent.leave()
})

onBeforeRouteLeave((_to, _from, next) => {
  if (agent.hasUnsaved) {
    const ok = window.confirm('草案有未保存修改，确定离开并丢弃吗？')
    if (!ok) {
      next(false)
      return
    }
  }
  next()
})

async function onCreateThread(): Promise<void> {
  if (agent.hasUnsaved) {
    const ok = window.confirm('当前草案未保存，创建新对话将离开当前编辑，是否继续？')
    if (!ok) return
  }
  const id = await agent.createThread()
  if (id) await router.push(`/agent/${id}`)
}

async function onSelectThread(id: string): Promise<void> {
  if (agent.hasUnsaved && id !== agent.activeThreadId) {
    const ok = window.confirm('草案有未保存修改，切换会话将保留本地未保存状态但可能丢失焦点编辑，是否继续？')
    if (!ok) return
  }
  await agent.selectThread(id)
  await router.push(`/agent/${id}`)
}

async function onSelectDraft(draftId: string): Promise<void> {
  const draft = agent.drafts.find((d) => d.id === draftId)
  if (!draft) return
  await agent.selectDraft(draftId)
  if (draft.threadId !== String(route.params.threadId ?? '')) {
    await router.push(`/agent/${draft.threadId}`)
  }
}

async function onCreateActivity(): Promise<void> {
  const draft = agent.activeDraft ?? (await agent.ensureDraftForActiveThread())
  if (!draft || createDisabledReason.value) return
  const activityId = await activity.createFromDraft(draft)
  if (activityId && agent.activeThreadId) {
    await router.push(`/agent/${agent.activeThreadId}/schedule/${activityId}`)
  }
}

async function onCopySuggestion(messageId: string): Promise<void> {
  const message = agent.messages.find((m) => m.id === messageId)
  if (!message?.suggestion) return
  if (agent.hasUnsaved) {
    const ok = window.confirm('当前草案有未保存修改，复制建议将覆盖这些修改，是否继续？')
    if (!ok) return
  }
  await agent.copySuggestion(message.suggestion)
}
</script>

<template>
  <div class="page-agent">
    <AppState v-if="agent.bootStatus === 'loading'" status="loading" title="正在打开私人 Agent" />
    <AppState
      v-else-if="agent.bootStatus === 'error'"
      status="error"
      :title="agent.bootError ?? '私人 Agent 不可用'"
      @retry="agent.bootstrap(threadId)"
    />
    <AgentLayout v-else variant="agent-v13">
      <template #sidebar>
        <AgentSidebar
          :threads="agent.threads"
          :drafts="agent.drafts"
          :active-thread-id="agent.activeThreadId"
          :draft-count="agent.draftCount"
          :pending-count="agent.pendingCount"
          :label="agent.label"
          @create="onCreateThread"
          @select-thread="onSelectThread"
          @select-draft="onSelectDraft"
          @open-settings="agent.openSettings(true)"
          @open-auth="agent.openSettings(true)"
        />
      </template>
      <template #conversation>
        <AgentConversation
          :thread-title="agent.activeThread?.title ?? '私人会话'"
          :messages="agent.messages"
          :status="agent.replyStatus"
          :error="agent.replyError"
          :label="agent.label"
          context-chip="当前草案"
          @ask="agent.ask"
          @stop="agent.stopReply"
          @retry="agent.ask"
          @copy-suggestion="onCopySuggestion"
        />
      </template>
      <template #panel>
        <DraftPanel
          :draft="agent.activeDraft"
          :save-error="agent.saveError"
          :create-error="activity.createError"
          :create-status="activity.createStatus"
          :create-disabled-reason="createDisabledReason"
          @patch="agent.patchDraft"
          @save="agent.saveActiveDraft()"
          @restore="(versionId, confirmed) => agent.restoreVersion(versionId, confirmed)"
          @create-activity="onCreateActivity"
        />
      </template>
    </AgentLayout>

    <AgentSettingsPanel
      :open="agent.settingsOpen"
      :authorizations="agent.authorizations"
      @close="agent.openSettings(false)"
    />
  </div>
</template>

<style scoped>
.page-agent {
  height: 100%;
  min-height: 0;
  padding: 12px;
  box-sizing: border-box;
}
</style>
