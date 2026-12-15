import { defineStore } from 'pinia'
import { ref } from 'vue'

export type CallState = 'idle' | 'calling' | 'incoming' | 'connected' | 'ended'
export type CallType = 'audio' | 'video'
export type CallEndReason =
  | 'COMPLETED'
  | 'CANCELLED'
  | 'REJECTED'
  | 'MISSED'
  | 'BUSY'
  | 'FAILED'
  | 'LOST'

/** Ringing beyond this is judged MISSED by the server (45s). */
export const CALL_RING_TIMEOUT_MS = 45_000

export interface RemoteUserInfo {
    id: string
    name: string
    avatar: string
    groupId?: string
}

export interface GroupCallInvite {
    groupId: string
    groupName: string
    inviterId: string
    inviterName: string
    inviterAvatar: string
    callType: CallType
    startTime: Date
    messageId?: string
}

export const useCallStore = defineStore('call', () => {
    const callState = ref<CallState>('idle')
    const callType = ref<CallType>('audio')
    const remoteUserInfo = ref<RemoteUserInfo | null>(null)
    const startTime = ref<Date | null>(null)
    const isMuted = ref(false)
    const isCameraOn = ref(true)
    const isFrontCamera = ref(true)
    const isSpeakerOn = ref(false) // For UI toggle state (though browser handles output)

    // Group Call State
    const callMode = ref<'p2p' | 'group'>('p2p')
    const participants = ref<Map<string, RemoteUserInfo & { status: 'connecting' | 'connected' | 'audio-only' }>>(new Map())

    // Group Call Invite State
    const groupCallInvite = ref<GroupCallInvite | null>(null)
    const activeGroupCall = ref<{
        groupId: string
        hostId: string
        callType: CallType
    } | null>(null)

    // Server-side session id (snowflake string). Never generated on the client.
    const currentCallId = ref<string | null>(null)
    const endReason = ref<CallEndReason | null>(null)

    let callingTimeout: any = null
    /** Registered by WebRTCService so ring timeouts can cancel/clean server state. */
    let callTimeoutHandler: (() => void) | null = null

    // Actions
    function startCall(userInfo: RemoteUserInfo, type: CallType = 'audio', mode: 'p2p' | 'group' = 'p2p') {
        callState.value = 'calling'
        callType.value = type
        callMode.value = mode
        remoteUserInfo.value = userInfo
        currentCallId.value = null
        endReason.value = null
        isMuted.value = false
        isCameraOn.value = type === 'video'
        isSpeakerOn.value = type === 'video' // Default to speaker for video calls

        // Initialize participants
        participants.value.clear()
        if (mode === 'group') {
            // In group mode, DO NOT add the group itself as a participant
            // addParticipant(userInfo) 
        }

        // Ring timeout aligned with the server (45s -> MISSED).
        if (callingTimeout) clearTimeout(callingTimeout)
        callingTimeout = setTimeout(() => {
            if (callState.value !== 'calling') return
            if (callTimeoutHandler) {
                // The handler cancels the server session and ends the call.
                callTimeoutHandler()
                return
            }
            endReason.value = 'MISSED'
            endCall()
        }, CALL_RING_TIMEOUT_MS)
    }

    function setCallTimeoutHandler(handler: (() => void) | null) {
        callTimeoutHandler = handler
    }

    function setCurrentCallId(callId: string | null) {
        currentCallId.value = callId ? String(callId) : null
    }

    function setEndReason(reason: CallEndReason | null) {
        endReason.value = reason
    }

    function incomingCall(userInfo: RemoteUserInfo, type: CallType = 'audio', mode: 'p2p' | 'group' = 'p2p') {
        callState.value = 'incoming'
        callType.value = type
        callMode.value = mode
        remoteUserInfo.value = userInfo
        endReason.value = null
        isMuted.value = false
        isCameraOn.value = type === 'video'
        isSpeakerOn.value = type === 'video'

        participants.value.clear()
        if (mode === 'group') {
            addParticipant(userInfo, 'connected') // The caller is already "connected" in terms of presence
        }

        // Ringing must expire on the callee too (caller may die before canceling).
        if (callingTimeout) clearTimeout(callingTimeout)
        callingTimeout = setTimeout(() => {
            if (callState.value !== 'incoming') return
            if (callTimeoutHandler) {
                callTimeoutHandler()
                return
            }
            endReason.value = 'MISSED'
            endCall()
        }, CALL_RING_TIMEOUT_MS)
    }

    function addParticipant(user: RemoteUserInfo, status: 'connecting' | 'connected' | 'audio-only' = 'connecting') {
        participants.value.set(user.id, { ...user, status })
    }

    function updateParticipantStatus(userId: string, status: 'connecting' | 'connected' | 'audio-only') {
        const p = participants.value.get(userId)
        if (p) {
            p.status = status
            participants.value.set(userId, p)
        }
    }

    function removeParticipant(userId: string) {
        participants.value.delete(userId)
    }

    function connectCall() {
        if (callingTimeout) clearTimeout(callingTimeout)
        callState.value = 'connected'
        startTime.value = new Date()
    }

    function endCall() {
        if (callingTimeout) clearTimeout(callingTimeout)
        callState.value = 'ended'
        startTime.value = null

        // ✅ 优化: 0.5秒延迟,给用户简短的视觉反馈
        setTimeout(() => {
            if (callState.value === 'ended') {
                reset()
            }
        }, 500)
    }

    function reset() {
        if (callingTimeout) clearTimeout(callingTimeout)
        callState.value = 'idle'
        callType.value = 'audio'
        callMode.value = 'p2p'
        remoteUserInfo.value = null
        startTime.value = null
        isMuted.value = false
        isCameraOn.value = true
        isFrontCamera.value = true
        isSpeakerOn.value = false
        participants.value.clear()
        groupCallInvite.value = null
        activeGroupCall.value = null
        currentCallId.value = null
        endReason.value = null
    }

    // Group Call Invite Methods
    function receiveGroupCallInvite(invite: GroupCallInvite) {
        groupCallInvite.value = invite
        console.log('[CallStore] 收到群聊邀请:', invite)
    }

    function clearGroupCallInvite() {
        groupCallInvite.value = null
    }

    function joinGroupCall(groupId: string, hostId: string, type: CallType) {
        activeGroupCall.value = { groupId, hostId, callType: type }
        callState.value = 'calling'
        callMode.value = 'group'
        callType.value = type
    }

    function endGroupCall() {
        activeGroupCall.value = null
        groupCallInvite.value = null
        endCall()
    }

    return {
        callState,
        callType,
        callMode,
        remoteUserInfo,
        participants,
        startTime,
        isMuted,
        isCameraOn,
        isFrontCamera,
        isSpeakerOn,
        groupCallInvite,
        activeGroupCall,
        currentCallId,
        endReason,
        startCall,
        incomingCall,
        connectCall,
        endCall,
        reset,
        setCurrentCallId,
        setEndReason,
        setCallTimeoutHandler,
        addParticipant,
        updateParticipantStatus,
        removeParticipant,
        receiveGroupCallInvite,
        clearGroupCallInvite,
        joinGroupCall,
        endGroupCall
    }
})
