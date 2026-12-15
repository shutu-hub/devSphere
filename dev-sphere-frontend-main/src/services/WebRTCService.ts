import { shallowRef } from 'vue'
import { getPlatform } from '../platform'
import { useCallStore, type CallEndReason, type CallType } from '../stores/callStore'
import { useSessionStore } from '../stores/sessionStore'
import { useUiStore } from '../stores/uiStore'
import { useUserStore } from '../stores/userStore'
import callService, { CallApiError, describeCallError } from './callService'
import wsService, { WSReqType, WSStatus } from './WebSocketService'

/** Public STUN used until `GET /calls/ice-servers` answers (or when it fails). */
const FALLBACK_ICE_SERVERS: RTCIceServer[] = [
    { urls: 'stun:stun.l.google.com:19302' },
    { urls: 'stun:stun1.l.google.com:19302' },
    { urls: 'stun:stun2.l.google.com:19302' },
]

let iceConfiguration: RTCConfiguration = { iceServers: FALLBACK_ICE_SERVERS }
let iceExpiresAt = 0
let icePending: Promise<void> | null = null

/**
 * Pull STUN/TURN (temporary TURN credentials) once per TTL.
 * Never blocks a call: on failure the public STUN list stays in place.
 */
export async function ensureIceServers(force = false): Promise<void> {
    if (!force && Date.now() < iceExpiresAt) return
    if (icePending) return icePending
    icePending = (async () => {
        try {
            const config = await callService.iceServers()
            const servers = (config?.iceServers ?? []).filter((item) => Boolean(item?.urls))
            if (servers.length) {
                iceConfiguration = { ...iceConfiguration, iceServers: servers as RTCIceServer[] }
                const ttl = Math.max((config.ttlSeconds ?? 600) - 60, 30)
                iceExpiresAt = Date.now() + ttl * 1000
                return
            }
            iceExpiresAt = Date.now() + 60_000
        } catch (error) {
            console.warn('[WebRTC] ICE 配置拉取失败，降级公共 STUN', error)
            iceExpiresAt = Date.now() + 60_000
        } finally {
            icePending = null
        }
    })()
    return icePending
}

function notify(message: string, tone: 'info' | 'success' | 'error' = 'error'): void {
    try {
        useUiStore().pushToast(message, tone)
    } catch {
        console.warn('[WebRTC]', message)
    }
}

/** Identity of the signed-in user, shared by web (localStorage) and desktop (session). */
function resolveSelf(): { id: string; name: string; avatar: string } {
    let id = ''
    let name = ''
    let avatar = ''

    try {
        const session = useSessionStore()
        const user = session.snapshot.user
        if (user) {
            id = String(user.id ?? '')
            name = user.displayName ?? ''
            avatar = user.avatarUrl ?? ''
        }
    } catch {
        // Pinia not ready — fall through to localStorage.
    }

    if (!id) {
        try {
            const userStore = useUserStore()
            const info = userStore.userInfo as Record<string, unknown> | null
            if (info) {
                id = String(info.id ?? info.uid ?? '')
                name = String(info.realName ?? info.username ?? '')
                avatar = String(info.headUrl ?? info.avatar ?? '')
            }
        } catch {
            // ignore
        }
    }

    if (!id) {
        try {
            const raw = JSON.parse(localStorage.getItem('userInfo') || '{}') as Record<string, unknown>
            id = String(raw.id ?? raw.uid ?? '')
            name = String(raw.realName ?? raw.username ?? '')
            avatar = String(raw.headUrl ?? raw.avatar ?? '')
        } catch {
            // ignore
        }
    }

    return { id, name: name || 'Unknown', avatar: avatar || 'default' }
}

class WebRTCService {
    // 多对等连接支持: Map<用户ID, RTCPeerConnection>
    private peerConnections: Map<string, RTCPeerConnection> = new Map()

    // 本地媒体流(所有连接共享)
    private localMediaStream: MediaStream | null = null
    public localStream = shallowRef<MediaStream | null>(null)

    // 远程媒体流: Map<用户ID, MediaStream>
    public remoteStreams = shallowRef<Map<string, MediaStream>>(new Map())

    // 单个远程流(兼容 P2P UI)
    public remoteStream = shallowRef<MediaStream | null>(null)

    private targetId: string = ''

    // 待处理的 offer 和 ICE 候选队列
    private pendingOffers: Map<string, RTCSessionDescriptionInit> = new Map()
    private candidateQueues: Map<string, RTCIceCandidateInit[]> = new Map()

    /**
     * Desktop (Electron) keeps a single authenticated WS connection in the main
     * process, so signaling goes through the platform bridge. The web build still
     * uses the legacy `WebSocketService` facade.
     */
    private readonly usePlatformRealtime: boolean

    constructor() {
        const platform = getPlatform()
        this.usePlatformRealtime = Boolean(platform.realtime)
        if (platform.realtime) {
            platform.realtime.onEvent((event) => {
                if (event.kind === 'rtc') void this.handleSignal(event.raw)
            })
        } else {
            wsService.registerRtcHandler(this.handleSignal.bind(this))
        }
    }

    private isSignalingReady(): boolean {
        if (this.usePlatformRealtime) return true
        return wsService.status.value === WSStatus.OPEN
    }

    /* ---------------------------------------------------------------------
     * Server session helpers
     * ------------------------------------------------------------------- */

    /** POST /calls — returns the server callId, or null when degraded to WS-only. */
    private async createServerCall(type: CallType, mode: 'p2p' | 'group'): Promise<string | null> {
        if (getPlatform().kind === 'fixture') return null
        const callType = type === 'video' ? 'VIDEO' : 'AUDIO'
        try {
            const view = mode === 'p2p'
                ? await callService.create({ scope: 'P2P', calleeUserId: this.targetId, callType })
                : await callService.create({ scope: 'GROUP', groupId: this.targetId, callType })
            const callId = view?.callId ? String(view.callId) : null
            if (callId) useCallStore().setCurrentCallId(callId)
            return callId
        } catch (error) {
            const code = error instanceof CallApiError ? error.code : ''
            // Terminal rejections: do not fall back to WS-only.
            if (
                code === 'CALL_BUSY' ||
                code === 'CALL_SELF_INVITE' ||
                code === 'CALL_PARTICIPANT_LIMIT' ||
                code === 'CALL_DISABLED' ||
                code === 'CALL_ACCESS_DENIED'
            ) {
                throw error
            }
            console.warn('[WebRTC] 创建通话会话失败，降级为仅信令', error)
            return null
        }
    }

    /** Calibrate the local end reason from the authoritative CallView. */
    private async refreshEndReason(callId: string | null): Promise<void> {
        if (!callId || getPlatform().kind === 'fixture') return
        try {
            const view = await callService.detail(callId)
            if (view?.endReason) useCallStore().setEndReason(view.endReason)
        } catch {
            // Detail is best-effort; WS signaling already drove the UI.
        }
    }

    /**
     * Reconnect safety net (doc §6.3): if the server already ended the session,
     * drop the local call UI instead of showing a zombie "connected" call.
     */
    async syncCallState(): Promise<void> {
        const callStore = useCallStore()
        const callId = callStore.currentCallId
        if (!callId) return
        if (callStore.callState !== 'calling' && callStore.callState !== 'connected' && callStore.callState !== 'incoming') {
            return
        }
        try {
            const view = await callService.detail(callId)
            if (view?.status === 'ENDED') {
                callStore.setEndReason(view.endReason ?? 'LOST')
                this.cleanup()
                callStore.endCall()
            }
        } catch {
            // Offline or session gone — keep local state until the next signal.
        }
    }

    private abortCall(message: string): void {
        notify(message)
        this.cleanup()
        useCallStore().reset()
    }

    /* ---------------------------------------------------------------------
     * Calling flows
     * ------------------------------------------------------------------- */

    // 发起通话
    async startCall(targetId: string, targetUserInfo: any, type: CallType = 'audio', mode: 'p2p' | 'group' = 'p2p') {
        const callStore = useCallStore()

        if (callStore.callState !== 'idle') {
            notify('当前已有通话进行中', 'info')
            return
        }

        const selfId = resolveSelf().id
        if (mode === 'p2p' && String(targetId) === selfId) {
            notify('不能呼叫自己')
            return
        }

        if (!this.isSignalingReady()) {
            if (!this.usePlatformRealtime) wsService.ensureConnected()
            notify('网络连接未就绪，请稍后再试')
            return
        }

        this.targetId = targetId
        callStore.startCall(targetUserInfo, type, mode)
        callStore.setCallTimeoutHandler(() => {
            void this.cancelOnRingTimeout()
        })

        try {
            await ensureIceServers()
            await this.createServerCall(type, mode)
        } catch (error) {
            this.abortCall(describeCallError(error))
            return
        }

        if (mode === 'p2p') {
            await this.startP2POffer(targetId)
            return
        }

        // 群聊模式：主叫先建会话，再逐个邀请（由 UI 调 inviteUsers）
        try {
            await this.initLocalMedia()
        } catch (error) {
            this.abortCall(describeCallError(error))
            return
        }
        callStore.connectCall()

        callStore.activeGroupCall = {
            groupId: targetId,
            hostId: resolveSelf().id,
            callType: type
        }
    }

    private async startP2POffer(targetId: string): Promise<void> {
        try {
            await this.initLocalMedia()
        } catch {
            this.abortCall('无法访问摄像头/麦克风')
            return
        }

        await this.createPeerConnection(targetId)
        const pc = this.peerConnections.get(targetId)
        if (!pc) return
        const offer = await pc.createOffer()
        await pc.setLocalDescription(offer)
        this.sendSignal('offer', offer, targetId)
    }

    // 邀请用户加入通话(群聊模式)
    async inviteUsers(users: any[]) {
        const callStore = useCallStore()
        if (callStore.callMode !== 'group') return

        for (const user of users) {
            const userId = String(user.id)
            if (!userId || this.peerConnections.has(userId)) continue

            callStore.addParticipant({ ...user, id: userId })

            await this.createPeerConnection(userId)
            const pc = this.peerConnections.get(userId)
            if (pc) {
                const offer = await pc.createOffer()
                await pc.setLocalDescription(offer)
                this.sendSignal('offer', offer, userId)
            }
        }
    }

    // 加入群聊通话
    async joinGroupCall(groupId: string, hostId: string, callType: CallType) {
        const callStore = useCallStore()

        if (callStore.callState !== 'idle') {
            notify('当前已有通话进行中', 'info')
            return
        }

        if (!this.isSignalingReady()) {
            if (!this.usePlatformRealtime) wsService.ensureConnected()
            notify('网络连接未就绪，请稍后再试')
            return
        }

        this.targetId = groupId
        callStore.joinGroupCall(groupId, hostId, callType)
        callStore.setCallTimeoutHandler(() => {
            void this.cancelOnRingTimeout()
        })

        await ensureIceServers()

        try {
            await this.initLocalMedia()
        } catch {
            this.abortCall('无法访问摄像头/麦克风')
            return
        }

        await this.createPeerConnection(hostId)
        const pc = this.peerConnections.get(hostId)
        if (pc) {
            const offer = await pc.createOffer()
            await pc.setLocalDescription(offer)
            this.sendGroupJoinSignal('offer', offer, hostId, groupId)
        }

        callStore.connectCall()
    }

    // 处理来电
    async handleIncomingCall(senderId: string, senderUserInfo: any, offer: RTCSessionDescriptionInit, mode: 'p2p' | 'group' = 'p2p') {
        const callStore = useCallStore()

        if (callStore.callState !== 'idle' && callStore.callState !== 'ended') {
            this.sendSignal('busy', null, senderId)
            return
        }

        this.targetId = senderUserInfo.groupId || senderId
        const type: CallType = senderUserInfo.callType || 'audio'

        callStore.incomingCall(senderUserInfo, type, mode)
        callStore.setCallTimeoutHandler(() => {
            void this.cancelOnRingTimeout()
        })
        this.pendingOffers.set(senderId, offer)
        void ensureIceServers()
    }

    // 接听通话
    async acceptCall() {
        const callStore = useCallStore()
        let targetId = this.targetId

        if (callStore.callMode === 'group') {
            const inviterId = this.pendingOffers.keys().next().value
            if (inviterId) {
                targetId = inviterId
            }
        }

        const offer = this.pendingOffers.get(targetId)
        if (!offer) {
            this.abortCall('通话已结束')
            return
        }

        const callId = callStore.currentCallId
        if (callId) {
            try {
                await callService.accept(callId)
            } catch (error) {
                const code = error instanceof CallApiError ? error.code : ''
                if (code === 'CALL_NOT_FOUND' || code === 'CALL_ACCESS_DENIED') {
                    this.abortCall(describeCallError(error))
                    return
                }
                // Server also flips RINGING -> ACTIVE on the signaling `answer`.
                console.warn('[WebRTC] accept 上报失败，继续以信令接听', error)
            }
        }

        try {
            await this.initLocalMedia()
        } catch {
            this.abortCall('无法访问摄像头/麦克风')
            return
        }

        await ensureIceServers()
        await this.createPeerConnection(targetId)
        const pc = this.peerConnections.get(targetId)

        if (!pc) {
            this.abortCall('通话连接创建失败')
            return
        }

        await pc.setRemoteDescription(new RTCSessionDescription(offer))
        this.pendingOffers.delete(targetId)

        // 处理队列中的 ICE 候选
        const queue = this.candidateQueues.get(targetId) || []
        while (queue.length > 0) {
            const candidate = queue.shift()
            if (candidate) {
                await pc.addIceCandidate(new RTCIceCandidate(candidate))
            }
        }

        const answer = await pc.createAnswer()
        await pc.setLocalDescription(answer)
        this.sendSignal('answer', answer, targetId)

        callStore.connectCall()
    }

    // 拒绝通话
    async rejectCall() {
        const callStore = useCallStore()
        const callId = callStore.currentCallId
        const targetId = this.targetId

        callStore.setEndReason('REJECTED')
        callStore.reset()

        this.sendSignal('reject', null, targetId)
        if (callId) {
            try {
                await callService.reject(callId)
            } catch (error) {
                console.warn('[WebRTC] 拒接上报失败', error)
            }
        }
        this.cleanup()
    }

    // 挂断通话
    async hangup() {
        const callStore = useCallStore()
        const callId = callStore.currentCallId
        const peers = Array.from(this.peerConnections.keys())
        const reason: CallEndReason =
            callStore.callState === 'connected'
                ? 'COMPLETED'
                : callStore.callState === 'incoming'
                    ? 'REJECTED'
                    : 'CANCELLED'

        callStore.setEndReason(reason)
        callStore.endCall()

        peers.forEach((peerId) => this.sendSignal('hangup', null, peerId))

        if (callId) {
            try {
                await callService.hangup(callId)
            } catch (error) {
                console.warn('[WebRTC] 挂断上报失败', error)
            }
        }

        this.cleanup()
    }

    /** Ringing timed out locally: cancel the server session and tear down. */
    private async cancelOnRingTimeout(): Promise<void> {
        const callStore = useCallStore()
        const state = callStore.callState
        if (state !== 'calling' && state !== 'incoming') return

        const callId = callStore.currentCallId
        const peers = Array.from(this.peerConnections.keys())

        callStore.setEndReason('MISSED')
        // Caller cancels the ringing offer; a callee only drops local UI.
        if (state === 'calling') {
            peers.forEach((peerId) => this.sendSignal('hangup', null, peerId))
        }
        if (callId) {
            try {
                await callService.hangup(callId)
            } catch {
                // Server timers mark it MISSED anyway.
            }
        }

        this.cleanup()
        callStore.endCall()
    }

    // 处理信令消息
    async handleSignal(data: any) {
        const callStore = useCallStore()
        if (!data || typeof data !== 'object') return

        const { type, payload, senderId, senderUserInfo } = data
        const callId = data.callId != null ? String(data.callId) : ''
        if (callId && !callStore.currentCallId) {
            callStore.setCurrentCallId(callId)
        }

        switch (type) {
            case 'offer': {
                const joinAction = senderUserInfo?.action === 'JOIN_GROUP_CALL'

                if (joinAction) {
                    console.log('[WebRTC] 收到成员加入群聊请求:', senderId)
                    callStore.addParticipant(senderUserInfo, 'connecting')

                    await ensureIceServers()
                    await this.createPeerConnection(senderId)
                    const pc = this.peerConnections.get(senderId)

                    if (pc) {
                        await pc.setRemoteDescription(new RTCSessionDescription(payload))
                        const answer = await pc.createAnswer()
                        await pc.setLocalDescription(answer)
                        this.sendSignal('answer', answer, senderId)
                    }

                    this.notifyOtherParticipants(senderId, senderUserInfo)
                    break
                }

                // 群聊中的新成员
                if (callStore.callState === 'connected' && callStore.callMode === 'group') {
                    console.log('[WebRTC] Received offer from new peer in group call:', senderId)
                    callStore.addParticipant(senderUserInfo, 'connected')

                    await ensureIceServers()
                    await this.createPeerConnection(senderId)
                    const pc = this.peerConnections.get(senderId)
                    if (pc) {
                        await pc.setRemoteDescription(new RTCSessionDescription(payload))
                        const answer = await pc.createAnswer()
                        await pc.setLocalDescription(answer)
                        this.sendSignal('answer', answer, senderId)
                    }
                } else if (senderId && senderUserInfo) {
                    // 普通来电
                    await this.handleIncomingCall(senderId, senderUserInfo, payload, senderUserInfo.callMode || 'p2p')
                }
                break
            }

            case 'answer': {
                const pc = this.peerConnections.get(senderId)
                if (pc) {
                    await pc.setRemoteDescription(new RTCSessionDescription(payload))
                    if (senderId === this.targetId && callStore.callState === 'calling') {
                        callStore.connectCall()
                    }
                    callStore.updateParticipantStatus(senderId, 'connected')
                }
                break
            }

            case 'candidate':
                if (payload) {
                    const pc = this.peerConnections.get(senderId)
                    if (pc && pc.remoteDescription) {
                        await pc.addIceCandidate(new RTCIceCandidate(payload))
                    } else {
                        // 加入队列等待处理
                        if (!this.candidateQueues.has(senderId)) {
                            this.candidateQueues.set(senderId, [])
                        }
                        this.candidateQueues.get(senderId)?.push(payload)
                    }
                }
                break

            case 'hangup':
                if (callStore.callMode === 'p2p') {
                    callStore.setEndReason(callStore.callState === 'connected' ? 'COMPLETED' : 'CANCELLED')
                    this.cleanup()
                    callStore.endCall()
                    void this.refreshEndReason(callId)
                } else {
                    this.closePeerConnection(senderId)
                    callStore.removeParticipant(senderId)
                    if (this.peerConnections.size === 0) {
                        callStore.setEndReason('COMPLETED')
                        this.cleanup()
                        callStore.endCall()
                    }
                }
                break

            case 'busy':
            case 'reject':
                if (callStore.callMode === 'p2p') {
                    callStore.setEndReason(type === 'busy' ? 'BUSY' : 'REJECTED')
                    notify(type === 'busy' ? '对方忙线' : '对方已拒绝')
                    this.cleanup()
                    callStore.endCall()
                    void this.refreshEndReason(callId)
                } else {
                    callStore.removeParticipant(senderId)
                }
                break

            case 'new_member': {
                // 收到新成员加入通知
                const { newMemberId, newMemberInfo } = data
                console.log('[WebRTC] 收到新成员通知,建立连接:', newMemberId)
                callStore.addParticipant(newMemberInfo, 'connecting')

                await ensureIceServers()
                await this.createPeerConnection(newMemberId)
                const newPc = this.peerConnections.get(newMemberId)
                if (newPc) {
                    const offer = await newPc.createOffer()
                    await newPc.setLocalDescription(offer)
                    this.sendSignal('offer', offer, newMemberId)
                }
                break
            }

            default:
                break
        }
    }

    // 初始化本地媒体流
    private async initLocalMedia() {
        const callStore = useCallStore()
        if (this.localMediaStream) return

        const wantsVideo = callStore.callType === 'video'
        const baseAudio: MediaTrackConstraints = {
            echoCancellation: true,
            noiseSuppression: true,
            autoGainControl: true
        }
        const videoConstraints: MediaTrackConstraints = {
            width: { ideal: 1280 },
            height: { ideal: 720 },
            frameRate: { ideal: 30, max: 30 }
        }

        let stream: MediaStream
        try {
            stream = await navigator.mediaDevices.getUserMedia({
                audio: baseAudio,
                video: wantsVideo ? videoConstraints : false
            })
        } catch (error) {
            // Desktop cameras are usually external: `facingMode` constraints fail there.
            if (!wantsVideo) throw error
            stream = await navigator.mediaDevices.getUserMedia({ audio: baseAudio, video: true })
        }

        this.localMediaStream = stream
        this.localStream.value = stream
        if (wantsVideo) callStore.isCameraOn = true
        this.updateMediaState()
    }

    // 创建对等连接
    private async createPeerConnection(targetId: string) {
        if (this.peerConnections.has(targetId)) return

        console.log('[WebRTC] Creating PC for', targetId)
        const pc = new RTCPeerConnection(iceConfiguration)

        // 添加本地轨道
        if (this.localMediaStream) {
            this.localMediaStream.getTracks().forEach(track => {
                pc.addTrack(track, this.localMediaStream!)
            })
        } else {
            // 受叫方在接听前就可能收到 offer：先占位一个 recvonly 轨，避免 SDP 无媒体行
            if (useCallStore().callType === 'video') {
                pc.addTransceiver('video', { direction: 'recvonly' })
            }
            pc.addTransceiver('audio', { direction: 'recvonly' })
        }

        // ICE 候选处理
        pc.onicecandidate = (event) => {
            if (event.candidate) {
                this.sendSignal('candidate', event.candidate.toJSON(), targetId)
            }
        }

        // 连接状态监听
        pc.onconnectionstatechange = () => {
            console.log(`[WebRTC] Connection state with ${targetId}:`, pc.connectionState)
            this.connectionState.value = pc.connectionState
            if (pc.connectionState === 'failed') {
                const callStore = useCallStore()
                callStore.setEndReason('LOST')
                notify('通话连接中断')
                this.cleanup()
                callStore.endCall()
            }
        }

        // 远程轨道处理
        pc.ontrack = (event) => {
            const remote = event.streams[0]
            console.log(`[WebRTC] Received remote track from ${targetId}`, remote)
            if (!remote) return
            const newMap = new Map(this.remoteStreams.value)
            newMap.set(targetId, remote)
            this.remoteStreams.value = newMap

            if (!this.remoteStream.value) {
                this.remoteStream.value = remote
            }
        }

        this.peerConnections.set(targetId, pc)
    }

    // 关闭对等连接
    private closePeerConnection(targetId: string) {
        const pc = this.peerConnections.get(targetId)
        if (pc) {
            pc.close()
            this.peerConnections.delete(targetId)
        }

        const newMap = new Map(this.remoteStreams.value)
        newMap.delete(targetId)
        this.remoteStreams.value = newMap

        if (this.remoteStream.value && !newMap.size) {
            this.remoteStream.value = null
        }
    }

    // 通知其他参与者有新成员加入
    private notifyOtherParticipants(newMemberId: string, newMemberInfo: any) {
        const callStore = useCallStore()

        callStore.participants.forEach((participant, participantId) => {
            if (participantId !== newMemberId && participant.status === 'connected') {
                console.log(`[WebRTC] 通知 ${participantId} 与新成员 ${newMemberId} 建立连接`)

                this.sendFrame(participantId, {
                    type: 'new_member',
                    callId: callStore.currentCallId ?? undefined,
                    newMemberId,
                    newMemberInfo
                })
            }
        })
    }

    // 发送信令
    private sendSignal(type: string, payload: any, targetId: string) {
        const callStore = useCallStore()
        const self = resolveSelf()

        this.sendFrame(targetId, {
            type,
            payload,
            callId: callStore.currentCallId ?? undefined,
            senderId: self.id,
            senderUserInfo: {
                id: self.id,
                name: self.name,
                avatar: self.avatar,
                callType: callStore.callType,
                callMode: callStore.callMode,
                groupId: callStore.callMode === 'group' ? this.targetId : undefined
            }
        })
    }

    // 发送加入群聊信令
    private sendGroupJoinSignal(type: string, payload: any, targetId: string, groupId: string) {
        const callStore = useCallStore()
        const self = resolveSelf()

        this.sendFrame(targetId, {
            type,
            payload,
            callId: callStore.currentCallId ?? undefined,
            senderId: self.id,
            senderUserInfo: {
                id: self.id,
                name: self.name,
                avatar: self.avatar,
                callType: callStore.callType,
                callMode: 'group',
                groupId,
                action: 'JOIN_GROUP_CALL'
            }
        })
    }

    /** Frame is a JSON string in `data` (legacy WS type=10 contract). */
    private sendFrame(targetId: string, frame: Record<string, unknown>): void {
        const data = JSON.stringify(frame)
        if (this.usePlatformRealtime) {
            const realtime = getPlatform().realtime
            if (!realtime) return
            void realtime.sendRtc({ targetId, data }).catch((error: unknown) => {
                console.warn('[WebRTC] 信令发送失败', error)
            })
            return
        }
        wsService.send({
            type: WSReqType.RTC_SIGNAL,
            userId: targetId,
            data
        })
    }

    // 更新媒体状态
    updateMediaState() {
        const callStore = useCallStore()
        if (this.localMediaStream) {
            this.localMediaStream.getAudioTracks().forEach(t => t.enabled = !callStore.isMuted)
            this.localMediaStream.getVideoTracks().forEach(t => t.enabled = callStore.isCameraOn)
        }
    }

    // 切换静音
    toggleMute() {
        const callStore = useCallStore()
        callStore.isMuted = !callStore.isMuted
        this.updateMediaState()
    }

    // 切换摄像头开关
    toggleVideo() {
        const callStore = useCallStore()
        callStore.isCameraOn = !callStore.isCameraOn
        this.updateMediaState()
    }

    // 切换前后摄像头（桌面多为外接摄像头，失败时静默保留原视频轨）
    async switchCamera() {
        const callStore = useCallStore()
        if (callStore.callType !== 'video' || !this.localMediaStream) return

        callStore.isFrontCamera = !callStore.isFrontCamera

        try {
            const devices = await navigator.mediaDevices.enumerateDevices()
            const cameras = devices.filter((device) => device.kind === 'videoinput')
            if (cameras.length < 2) {
                notify('仅检测到一个摄像头', 'info')
                return
            }

            const currentId = this.localMediaStream.getVideoTracks()[0]?.getSettings().deviceId
            const index = cameras.findIndex((device) => device.deviceId === currentId)
            const next = cameras[(index + 1 + cameras.length) % cameras.length]

            const videoStream = await navigator.mediaDevices.getUserMedia({
                video: { deviceId: { exact: next!.deviceId } }
            })
            const videoTrack = videoStream.getVideoTracks()[0]
            if (!videoTrack) return

            const oldTracks = this.localMediaStream.getVideoTracks()
            this.localMediaStream.addTrack(videoTrack)
            oldTracks.forEach((track) => {
                this.localMediaStream?.removeTrack(track)
                track.stop()
            })

            const merged = new MediaStream(this.localMediaStream.getTracks())
            this.localStream.value = merged

            // 替换所有连接中的视频轨道
            this.peerConnections.forEach(pc => {
                const sender = pc.getSenders().find(s => s.track?.kind === 'video')
                if (sender) void sender.replaceTrack(videoTrack)
            })

            this.updateMediaState()
        } catch (e) {
            console.warn('Switch camera failed', e)
        }
    }

    public connectionState = shallowRef<string>('new')

    /** Drop media + call UI without signaling (logout / session switch). */
    forceReset(): void {
        try {
            useCallStore().reset()
        } catch {
            // Pinia already disposed.
        }
        this.cleanup()
    }

    // 清理资源
    private cleanup() {
        if (this.localMediaStream) {
            this.localMediaStream.getTracks().forEach(t => t.stop())
            this.localMediaStream = null
        }
        this.peerConnections.forEach(pc => pc.close())
        this.peerConnections.clear()

        this.remoteStreams.value = new Map()
        this.remoteStream.value = null
        this.localStream.value = null
        this.pendingOffers.clear()
        this.candidateQueues.clear()
        this.connectionState.value = 'closed'
    }
}

export default new WebRTCService()
