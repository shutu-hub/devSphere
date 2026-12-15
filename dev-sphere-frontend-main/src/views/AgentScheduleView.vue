<script setup lang="ts">
import { computed, onMounted, onUnmounted, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AgentLayout from '../layouts/AgentLayout.vue'
import AgentSidebar from '../components/agent/AgentSidebar.vue'
import AgentConversation from '../components/agent/AgentConversation.vue'
import SchedulingPanel from '../components/agent/SchedulingPanel.vue'
import InvitationPreviewDialog from '../components/agent/InvitationPreviewDialog.vue'
import AgentSettingsPanel from '../components/agent/AgentSettingsPanel.vue'
import AppState from '../components/ui/AppState.vue'
import { useAgentStore } from '../stores/agentStore'
import { useActivityStore } from '../stores/activityStore'

const route = useRoute()
const router = useRouter()
const agent = useAgentStore()
const activity = useActivityStore()

const threadId = computed(() => String(route.params.threadId ?? ''))
const activityId = computed(() => String(route.params.activityId ?? ''))

watch(activityId, (id) => {
  if (id) void activity.load(id)
})

onMounted(async () => {
  if (agent.bootStatus !== 'ready') {
    await agent.bootstrap(threadId.value)
  } else if (threadId.value && threadId.value !== agent.activeThreadId) {
    await agent.selectThread(threadId.value)
  }
  if (activityId.value) await activity.load(activityId.value)
})

onUnmounted(() => {
  activity.leave()
  agent.stopReply()
})

async function onSelectThread(id: string): Promise<void> {
  await agent.selectThread(id)
  await router.push(`/agent/${id}`)
}

async function onCreateThread(): Promise<void> {
  const id = await agent.createThread()
  if (id) await router.push(`/agent/${id}`)
}

async function onSelectDraft(draftId: string): Promise<void> {
  await agent.selectDraft(draftId)
  if (agent.activeThreadId) await router.push(`/agent/${agent.activeThreadId}`)
}
</script>

<template>
  <div class="page-schedule">
    <AppState
      v-if="agent.bootStatus === 'loading' || activity.status === 'loading'"
      status="loading"
      title="正在打开时间协调"
    />
    <AgentLayout v-else variant="schedule-v14">
      <template #sidebar>
        <AgentSidebar
          :threads="agent.threads"
          :drafts="agent.drafts"
          :active-thread-id="agent.activeThreadId"
          :draft-count="agent.draftCount"
          :pending-count="agent.pendingCount"
          :label="agent.label ?? activity.label"
          @create="onCreateThread"
          @select-thread="onSelectThread"
          @select-draft="onSelectDraft"
          @open-settings="agent.openSettings(true)"
          @open-auth="agent.openSettings(true)"
        />
      </template>
      <template #conversation>
        <AgentConversation
          :thread-title="agent.activeThread?.title ?? activity.activity?.title ?? '时间协调'"
          :messages="agent.messages"
          :status="agent.replyStatus"
          :error="agent.replyError"
          :label="agent.label"
          context-chip="本次活动"
          @ask="agent.ask"
          @stop="agent.stopReply"
          @retry="agent.ask"
          @copy-suggestion="() => undefined"
        />
      </template>
      <template #panel>
        <SchedulingPanel
          :activity="activity.activity"
          :status="activity.status"
          :error="activity.error"
          :label="activity.label"
          @select="activity.selectCandidate"
          @preview="activity.openPreview()"
          @retry="activity.load(activityId)"
        />
      </template>
    </AgentLayout>

    <InvitationPreviewDialog
      :open="activity.previewOpen"
      :preview="activity.preview"
      :delivery="activity.delivery"
      :sending="activity.sending"
      @close="activity.closePreview()"
      @confirm-send="activity.confirmSend()"
    />

    <AgentSettingsPanel
      :open="agent.settingsOpen"
      :authorizations="agent.authorizations"
      @close="agent.openSettings(false)"
    />
  </div>
</template>

<style scoped>
.page-schedule {
  height: 100%;
  min-height: 0;
  padding: 12px;
  box-sizing: border-box;
}
</style>
