import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type { ActivityDraft } from '../features/agent/types'
import type {
  InvitationDeliveryResult,
  InvitationPreview,
  SharedActivity
} from '../features/activity/types'
import * as activityService from '../services/activityService'
import { getSendInvitationCallCount } from '../services/agentService'
import { resetActivityServiceState } from '../services/activityService'

export const useActivityStore = defineStore('desktop-activity', () => {
  const activity = ref<SharedActivity | null>(null)
  const status = ref<'idle' | 'loading' | 'ready' | 'error' | 'unsupported'>('idle')
  const error = ref<string | null>(null)
  const label = ref<string | null>(null)
  const preview = ref<InvitationPreview | null>(null)
  const delivery = ref<InvitationDeliveryResult | null>(null)
  const previewOpen = ref(false)
  const sending = ref(false)
  const createStatus = ref<'idle' | 'creating' | 'created' | 'error' | 'unsupported'>('idle')
  const createError = ref<string | null>(null)
  const createdActivityId = ref<string | null>(null)

  let loadGen = 0
  let selectGen = 0
  let sendGen = 0

  const selectedCandidate = computed(
    () => activity.value?.candidates.find((c) => c.id === activity.value?.selectedCandidateId) ?? null
  )

  const invitationSendCallsAtPreview = ref(0)

  async function load(activityId: string): Promise<void> {
    const token = ++loadGen
    status.value = 'loading'
    error.value = null
    delivery.value = null
    preview.value = null
    previewOpen.value = false
    const result = await activityService.getActivity(activityId)
    if (token !== loadGen) return
    if (result.status === 'fixture' || result.status === 'available') {
      activity.value = result.data
      label.value = result.status === 'fixture' ? result.label : null
      status.value = 'ready'
      return
    }
    activity.value = null
    label.value = null
    error.value = result.reason
    status.value = result.status === 'unsupported' ? 'unsupported' : 'error'
  }

  async function createFromDraft(draft: ActivityDraft): Promise<string | null> {
    createStatus.value = 'creating'
    createError.value = null
    createdActivityId.value = null
    const result = await activityService.createActivityFromDraft(draft)
    if (result.status === 'fixture' || result.status === 'available') {
      createStatus.value = 'created'
      createdActivityId.value = result.data.id
      activity.value = result.data
      label.value = result.status === 'fixture' ? result.label : label.value
      status.value = 'ready'
      return result.data.id
    }
    createStatus.value = result.status === 'unsupported' ? 'unsupported' : 'error'
    createError.value = result.reason
    return null
  }

  async function selectCandidate(candidateId: string): Promise<void> {
    if (!activity.value) return
    const activityId = activity.value.id
    const token = ++selectGen
    const result = await activityService.selectCandidate(activityId, candidateId)
    if (token !== selectGen || activity.value?.id !== activityId) return
    if (result.status === 'fixture' || result.status === 'available') {
      activity.value = result.data
      return
    }
    error.value = result.reason
  }

  async function openPreview(): Promise<boolean> {
    if (!activity.value?.selectedCandidateId) {
      error.value = '请先选择候选时间'
      return false
    }
    invitationSendCallsAtPreview.value = getSendInvitationCallCount()
    const result = await activityService.previewInvitation(
      activity.value.id,
      activity.value.selectedCandidateId
    )
    if (result.status === 'fixture' || result.status === 'available') {
      preview.value = result.data
      previewOpen.value = true
      delivery.value = null
      // Assert preview did not send
      if (getSendInvitationCallCount() !== invitationSendCallsAtPreview.value) {
        error.value = '预览阶段不应调用发送'
        return false
      }
      return true
    }
    error.value = result.reason
    return false
  }

  function closePreview(): void {
    previewOpen.value = false
  }

  async function confirmSend(): Promise<boolean> {
    if (!preview.value) return false
    const token = ++sendGen
    const activityId = activity.value?.id ?? preview.value.activityId
    sending.value = true
    error.value = null
    try {
      const result = await activityService.sendInvitation(preview.value)
      if (token !== sendGen || activity.value?.id !== activityId) return false
      if (result.status === 'fixture' || result.status === 'available') {
        delivery.value = result.data
        preview.value = { ...preview.value, status: result.data.status }
        const refreshed = await activityService.getActivity(activityId)
        if (token !== sendGen) return false
        if (refreshed.status === 'fixture' || refreshed.status === 'available') {
          activity.value = refreshed.data
        }
        return true
      }
      delivery.value = {
        invitationId: preview.value.id,
        status: result.status === 'unsupported' ? 'unsupported' : 'failed',
        deliveredCount: 0,
        failedCount: preview.value.recipients.length,
        message: result.reason,
        source: result.source,
        actuallySent: false
      }
      error.value = result.reason
      return false
    } finally {
      if (token === sendGen) sending.value = false
    }
  }

  function leave(): void {
    loadGen += 1
    selectGen += 1
    sendGen += 1
    activity.value = null
    status.value = 'idle'
    error.value = null
    preview.value = null
    delivery.value = null
    previewOpen.value = false
    sending.value = false
  }

  function clearForAccountSwitch(): void {
    leave()
    label.value = null
    createStatus.value = 'idle'
    createError.value = null
    createdActivityId.value = null
    resetActivityServiceState()
  }

  return {
    activity,
    status,
    error,
    label,
    preview,
    delivery,
    previewOpen,
    sending,
    createStatus,
    createError,
    createdActivityId,
    selectedCandidate,
    invitationSendCallsAtPreview,
    load,
    createFromDraft,
    selectCandidate,
    openPreview,
    closePreview,
    confirmSend,
    leave,
    clearForAccountSwitch
  }
})
