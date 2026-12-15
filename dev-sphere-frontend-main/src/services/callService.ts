import axios from 'axios'
import config from '../utils/config'
import { useUserStore } from '../stores/userStore'

/**
 * /im/v1 通话接口不走旧 request 封装：
 * 旧封装要求响应体为 { code: 200, data }，而 im 层接口直接返回业务对象。
 */
const imHttp = axios.create({
  baseURL: config.API_ABSOLUTE_URL,
  timeout: 10000,
  headers: { 'Content-Type': 'application/json;charset=utf-8' }
})

imHttp.interceptors.request.use((cfg) => {
  const userStore = useUserStore()
  if (userStore.token) {
    cfg.headers['Authorization'] = userStore.token
    cfg.headers['access_token'] = userStore.token
  }
  return cfg
})

export interface IceServerConfig {
  iceServers: RTCIceServer[]
  ttlSeconds: number
}

export interface CallParticipantView {
  userId: string
  role: string
  state: string
  joinedAt?: string
  leftAt?: string
}

export interface CallView {
  callId: string
  scope: string
  roomId: string
  groupId?: string
  callType: string
  status: 'RINGING' | 'ACTIVE' | 'ENDED'
  endReason?: string
  initiatorUserId: string
  calleeUserId?: string
  durationSeconds?: number
  startedAt: string
  answeredAt?: string
  endedAt?: string
  participants: CallParticipantView[]
}

export interface CreateCallRequest {
  scope: 'P2P' | 'GROUP'
  calleeUserId?: string
  groupId?: string
  callType: 'AUDIO' | 'VIDEO'
  clientMutationId?: string
}

export interface CallHistoryPage {
  items: CallView[]
  nextCursor: string | null
  hasMore: boolean
  upperBound: string | null
}

export const callService = {
  /** STUN + 带时效签名的 TURN 临时凭证 */
  async iceServers(): Promise<IceServerConfig> {
    const res = await imHttp.get<IceServerConfig>('/im/v1/calls/ice-servers')
    return res.data
  },

  async create(body: CreateCallRequest): Promise<CallView> {
    const res = await imHttp.post<CallView>('/im/v1/calls', body)
    return res.data
  },

  async get(callId: string): Promise<CallView> {
    const res = await imHttp.get<CallView>(`/im/v1/calls/${callId}`)
    return res.data
  },

  async accept(callId: string): Promise<CallView> {
    const res = await imHttp.post<CallView>(`/im/v1/calls/${callId}/accept`, {})
    return res.data
  },

  async reject(callId: string, reason?: string): Promise<CallView> {
    const res = await imHttp.post<CallView>(`/im/v1/calls/${callId}/reject`, { reason })
    return res.data
  },

  async hangup(callId: string): Promise<CallView> {
    const res = await imHttp.post<CallView>(`/im/v1/calls/${callId}/hangup`, {})
    return res.data
  },

  async history(cursor?: string | null, limit = 30): Promise<CallHistoryPage> {
    const res = await imHttp.get<CallHistoryPage>('/im/v1/calls/history', {
      params: { cursor: cursor || undefined, limit }
    })
    return res.data
  }
}

/** 后端要求 callId / userId 为十进制字符串，这里生成客户端幂等键 */
export function newClientMutationId(): string {
  const c: any = globalThis.crypto
  if (c && typeof c.randomUUID === 'function') {
    return c.randomUUID()
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (ch) => {
    const r = (Math.random() * 16) | 0
    const v = ch === 'x' ? r : (r & 0x3) | 0x8
    return v.toString(16)
  })
}

export default callService
