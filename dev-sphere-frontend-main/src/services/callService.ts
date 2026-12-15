import axios from 'axios'
import type {
  CallEndReasonCode,
  CallHistoryPageDto,
  CallIceServersDto,
  CallScopeCode,
  CallTypeCode,
  CallViewDto
} from '../../shared/contracts'
import { getPlatform } from '../platform'
import { useUserStore } from '../stores/userStore'
import config from '../utils/config'

/**
 * Call HTTP API (see devSphere-im/docs/im/call-frontend-integration.md).
 *
 * `/im/v1/**` returns bare business objects (no `{ code, msg, data }` envelope),
 * so the legacy `utils/request.ts` interceptor cannot be reused.
 *
 * Transport:
 * - Electron: routed through the main process (`platform.api.invoke`) because the
 *   packaged renderer is served from file:// and has no relative `/api` origin.
 * - Web / Fixture preview: a dedicated axios instance against `/api/im/v1`.
 */
// Gateway mount for the local stack: `/im/v1` 404s, `/devSphere/im/v1` responds.
// Override with VITE_CALL_HTTP_PREFIX when the gateway routes `/im/v1` directly.
const CALL_HTTP_PREFIX =
  (import.meta.env.VITE_CALL_HTTP_PREFIX as string | undefined) || '/devSphere/im/v1'

export class CallApiError extends Error {
  readonly code: string
  readonly status?: number
  readonly retryable: boolean

  constructor(
    code: string,
    message: string,
    options: { status?: number; retryable?: boolean } = {}
  ) {
    super(message)
    this.name = 'CallApiError'
    this.code = code
    this.status = options.status
    this.retryable = options.retryable ?? false
  }
}

export interface CreateCallInput {
  scope: CallScopeCode
  /** P2P only. */
  calleeUserId?: string
  /** GROUP only — equals the IM room id. */
  groupId?: string
  callType: CallTypeCode
  /** Same value replays the same callId (idempotent retry). */
  clientMutationId?: string
}

const http = axios.create({
  baseURL: config.API_ABSOLUTE_URL,
  timeout: 10_000,
  headers: { 'Content-Type': 'application/json;charset=utf-8' }
})

http.interceptors.request.use((request) => {
  const token = useUserStore().token
  if (token) {
    request.headers['Authorization'] = token
    request.headers['access_token'] = token
  }
  return request
})

http.interceptors.response.use(
  (response) => response.data,
  (error) => {
    const status = error?.response?.status as number | undefined
    const body = error?.response?.data as
      | { code?: unknown; message?: unknown; msg?: unknown; retryable?: unknown }
      | undefined
    const code = typeof body?.code === 'string' ? body.code : 'NETWORK_ERROR'
    const message =
      typeof body?.message === 'string'
        ? body.message
        : typeof body?.msg === 'string'
          ? body.msg
          : error?.message || '网络异常'
    return Promise.reject(
      new CallApiError(code, message, {
        status,
        retryable: Boolean(body?.retryable) || status == null || status >= 500
      })
    )
  }
)

function useMainProcess(): boolean {
  const platform = getPlatform()
  return platform.kind === 'electron' && typeof platform.api?.invoke === 'function'
}

type CallOperation =
  | 'calls.iceServers'
  | 'calls.create'
  | 'calls.detail'
  | 'calls.accept'
  | 'calls.reject'
  | 'calls.hangup'
  | 'calls.history'

async function invokeOperation(
  operation: CallOperation,
  input: Record<string, unknown>
): Promise<unknown> {
  const platform = getPlatform()
  const invoke = platform.api.invoke as unknown as (
    operation: CallOperation,
    input: Record<string, unknown>
  ) => Promise<unknown>
  try {
    return await invoke(operation, input)
  } catch (error) {
    const err = error as { code?: string; message?: string; status?: number; retryable?: boolean }
    throw new CallApiError(err?.code || 'CALL_REQUEST_FAILED', err?.message || '通话请求失败', {
      status: err?.status,
      retryable: err?.retryable ?? true
    })
  }
}

async function request<T>(
  method: 'GET' | 'POST',
  path: string,
  options: {
    operation: CallOperation
    input?: Record<string, unknown>
    params?: Record<string, unknown>
    body?: unknown
  }
): Promise<T> {
  if (useMainProcess()) {
    return (await invokeOperation(options.operation, options.input ?? {})) as T
  }
  // The response interceptor already unwraps to the bare business object.
  const payload = (await http.request({
    method,
    url: `${CALL_HTTP_PREFIX}${path}`,
    params: options.params,
    data: options.body
  })) as unknown as T
  return payload
}

export function newClientMutationId(): string {
  const cryptoApi = globalThis.crypto
  if (cryptoApi && typeof cryptoApi.randomUUID === 'function') {
    return cryptoApi.randomUUID()
  }
  return `cm_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`
}

/** Human-readable copy for the documented error codes. */
export function describeCallError(error: unknown): string {
  const code = error instanceof CallApiError ? error.code : ''
  switch (code) {
    case 'CALL_BUSY':
      return '对方正在通话中'
    case 'CALL_NOT_FOUND':
      return '通话已不存在'
    case 'CALL_ACCESS_DENIED':
      return '无权访问该通话'
    case 'CALL_STATE_CONFLICT':
      return '通话状态已变化'
    case 'CALL_SELF_INVITE':
      return '不能呼叫自己'
    case 'CALL_PARTICIPANT_LIMIT':
      return '群聊通话人数已满'
    case 'CALL_DISABLED':
      return '服务端已关闭通话功能'
    case 'RATE_LIMITED':
      return '操作过于频繁，请稍后再试'
    case 'AUTH_REQUIRED':
      return '登录已失效，请重新登录'
    default:
      return error instanceof Error ? error.message : '通话请求失败'
  }
}

export const callService = {
  /** STUN/TURN with temporary TURN credentials; cache for ttlSeconds - 60. */
  iceServers(): Promise<CallIceServersDto> {
    return request<CallIceServersDto>('GET', '/calls/ice-servers', {
      operation: 'calls.iceServers',
      input: {}
    })
  },

  create(input: CreateCallInput): Promise<CallViewDto> {
    const body: CreateCallInput = {
      ...input,
      clientMutationId: input.clientMutationId ?? newClientMutationId()
    }
    return request<CallViewDto>('POST', '/calls', {
      operation: 'calls.create',
      input: body as unknown as Record<string, unknown>,
      body
    })
  },

  detail(callId: string): Promise<CallViewDto> {
    return request<CallViewDto>('GET', `/calls/${encodeURIComponent(callId)}`, {
      operation: 'calls.detail',
      input: { callId }
    })
  },

  accept(callId: string): Promise<CallViewDto> {
    return request<CallViewDto>('POST', `/calls/${encodeURIComponent(callId)}/accept`, {
      operation: 'calls.accept',
      input: { callId },
      body: {}
    })
  },

  reject(callId: string, reason: CallEndReasonCode = 'REJECTED'): Promise<CallViewDto> {
    return request<CallViewDto>('POST', `/calls/${encodeURIComponent(callId)}/reject`, {
      operation: 'calls.reject',
      input: { callId, reason },
      body: { reason }
    })
  },

  hangup(callId: string): Promise<CallViewDto> {
    return request<CallViewDto>('POST', `/calls/${encodeURIComponent(callId)}/hangup`, {
      operation: 'calls.hangup',
      input: { callId },
      body: {}
    })
  },

  history(cursor?: string | null, limit = 30): Promise<CallHistoryPageDto> {
    return request<CallHistoryPageDto>('GET', '/calls/history', {
      operation: 'calls.history',
      input: { cursor: cursor ?? null, limit },
      params: { cursor: cursor ?? undefined, limit }
    })
  }
}

export default callService
