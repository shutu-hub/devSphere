import { app, BrowserWindow, desktopCapturer, dialog, ipcMain, net, powerMonitor, type DesktopCapturerSource, type IpcMainInvokeEvent } from 'electron';
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import WebSocket, { type RawData } from 'ws';
import { authError, identityRequest, isAuthUser, isTokenResponse, transportError } from './auth-policy.mjs';
import { sendChatRequest, validateChatRequest } from './chat-policy.mjs';
import { filesEndpointFromEnv, isHandle, validateCancelUploadInput } from './files-policy.mjs';
import { FilesRuntime } from './files-runtime.mjs';
import { endpointsFromEnv, isServiceId, requestHealth } from './health-policy.mjs';
import { buildPresenceSubscriptionFrame, validatePresenceSubscriptionsInput } from './presence-policy.mjs';
import { WS_SUBPROTOCOL, parseServerFrame } from '../src/shared/realtime/protocol.ts';
import { MAX_MESSAGE_WIRE_BYTES } from '../src/shared/lib/bytes.ts';
import { createAgentAudit } from './agent-audit';
import { CODEX_RUNTIME_NAME } from './agent-codex-client';
import { AgentSession, agentResult } from './agent-session';
import { isTrustedCaptureRequest, isTrustedDisplayRequest, isTrustedSpeakerRequest, parseRtcAuthorization, rtcAuthorizationTarget, rtcGrantAllows, rtcOriginsFromEnv } from './rtc-policy.mjs';
import { isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';
import { DictationSession, dictationEndpoint } from './dictation-session';
import { DictationDesktop } from './dictation-desktop';

const endpoints = endpointsFromEnv(process.env);
const filesEndpoint = filesEndpointFromEnv(process.env);
const rtcOrigins: string[] = rtcOriginsFromEnv(process.env.SYNCWAVE_RTC_SIGNAL_ORIGINS);
const rendererPath = path.join(__dirname, '../dist/index.html');
const devURL = process.env.SYNCWAVE_DEV_URL;
if (devURL && (app.isPackaged || devURL !== 'http://127.0.0.1:5173')) {
  throw new Error('Invalid development renderer URL');
}
const trustedURL = devURL ? new URL(devURL).href : pathToFileURL(rendererPath).href;
let window: BrowserWindow | null = null;
let rtcFileProtocolInstalled = false;
const pending = new Map<string, AbortController>();
type AuthUser = {
  id: string; username: string; display_name: string; bio: string;
  avatar_url: string | null; created_at: string; updated_at: string;
};
type AuthError = { code: string; message: string; request_id?: string; status: number };
type AuthTokens = { accessToken: string; refreshToken: string };
type TokenResponse = {
  access_token: string; refresh_token: string; token_type: string;
  expires_in: number; access_expires_at: string; refresh_expires_at: string;
  user?: AuthUser;
};
let tokens: AuthTokens | null = null;
type RtcScope = {
  callId: string; connected: boolean; micUntil: number; cameraUntil: number;
  microphone?: boolean;
  speakerAllowed?: boolean;
  choices?: { values: DesktopCapturerSource[]; until: number };
  display?: { source: DesktopCapturerSource; until: number };
};
let rtcScope: RtcScope | null = null;
let agentSession: AgentSession | null = null;
let dictation: DictationSession | null = null;
let dictationDesktop: DictationDesktop | null = null;
let agentAccountId: string | null = null;
let fileSessionEpoch = 0;
let fileRuntime: FilesRuntime | null = null;
const authPending = new Set<AbortController>();
const chatPending = new Set<AbortController>();
let authEpoch = 0;
let refreshInFlight: Promise<{ ok: true } | { ok: false; error: AuthError }> | null = null;
type RealtimeState = 'connecting' | 'open' | 'closed' | 'error';
type RealtimeConnection = {
  connectionId: string;
  socket: WebSocket | null;
  state: RealtimeState;
  ticketAbort: AbortController;
  error?: AuthError;
  settled: boolean;
  protocolFailed?: boolean;
  timer?: ReturnType<typeof setTimeout>;
  closeCode?: number;
  closeReason?: string;
  cancel?: () => void;
};
let realtime: RealtimeConnection | null = null;
type RealtimeConnectResult = {
  connectionId: string;
  state: RealtimeState;
  error?: AuthError;
  closeCode?: number;
  closeReason?: string;
};

function rawDataText(data: RawData): string {
  if (Buffer.isBuffer(data)) return data.toString('utf8');
  if (Array.isArray(data)) return Buffer.concat(data).toString('utf8');
  return Buffer.from(data).toString('utf8');
}

function parseJson(text: string): unknown {
  try { return JSON.parse(text); } catch { return null; }
}
function asUser(value: unknown): AuthUser | null {
  return isAuthUser(value) ? value as AuthUser : null;
}
function asTokens(value: unknown): TokenResponse | null {
  return isTokenResponse(value) ? value as TokenResponse : null;
}
function invalidResponse(): { ok: false; error: AuthError } {
  return { ok: false, error: { code: 'invalid_response', message: '身份服务返回了非预期响应。', status: 0 } };
}
function clearAuth() {
  agentAccountId = null;
  tokens = null;
  dictationDesktop?.syncAccount();
  authEpoch += 1;
}
function setTokens(accessToken: string, refreshToken: string) {
  tokens = { accessToken, refreshToken };
  authEpoch += 1;
}
function isInvalidSessionError(error: AuthError) {
  return error.status === 401 || error.code === 'invalid_refresh_token';
}
function credentialInput(value: unknown, withDisplayName: boolean): { username: string; password: string; display_name?: string } {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid auth input');
  const input = value as Record<string, unknown>;
  if (typeof input.username !== 'string' || typeof input.password !== 'string' ||
      input.username.length > 4096 || input.password.length > 4096) throw new Error('Invalid auth input');
  if (withDisplayName && input.display_name !== undefined && typeof input.display_name !== 'string') {
    throw new Error('Invalid auth input');
  }
  return {
    username: input.username, password: input.password,
    ...(withDisplayName && typeof input.display_name === 'string' ? { display_name: input.display_name } : {}),
  };
}
async function identityCall(method: string, path: string, token: string | null, body?: unknown, signal?: AbortSignal) {
  const controller = new AbortController();
  const abort = () => controller.abort();
  if (signal?.aborted) controller.abort();
  else signal?.addEventListener('abort', abort, { once: true });
  authPending.add(controller);
  try {
    const response = await identityRequest(endpoints.identity, method, path, token, body, controller.signal);
    if (response.error) return { ok: false as const, error: transportError(response.error) as AuthError };
    const parsed = parseJson(response.text);
    if (response.status >= 200 && response.status < 300) {
      return { ok: true as const, status: response.status as number, body: parsed };
    }
    return { ok: false as const, error: authError(response.status, response.text) as AuthError };
  } finally {
    signal?.removeEventListener('abort', abort);
    authPending.delete(controller);
  }
}
async function refreshSession(): Promise<{ ok: true } | { ok: false; error: AuthError }> {
  if (!tokens?.refreshToken) {
    return { ok: false, error: { code: 'invalid_refresh_token', message: '会话已过期，请重新登录。', status: 0 } };
  }
  const refreshToken = tokens.refreshToken;
  const epoch = authEpoch;
  const result = await identityCall('POST', '/v1/auth/refresh', null, { refresh_token: refreshToken });
  if (!result.ok) return result;
  const tokenBody = asTokens(result.body);
  if (!tokenBody) return invalidResponse();
  if (authEpoch !== epoch || tokens?.refreshToken !== refreshToken) {
    return { ok: false, error: { code: 'cancelled', message: '会话已变化，请重试。', status: 0 } };
  }
  setTokens(tokenBody.access_token, tokenBody.refresh_token);
  return { ok: true };
}
function refreshSessionOnce(): Promise<{ ok: true } | { ok: false; error: AuthError }> {
  if (!refreshInFlight) {
    refreshInFlight = refreshSession().finally(() => {
      refreshInFlight = null;
    });
  }
  return refreshInFlight;
}
function currentFileSession() {
  if (!tokens) return null;
  return { accessToken: tokens.accessToken, epoch: fileSessionEpoch };
}
async function refreshForFiles(): Promise<{ ok: true } | { ok: false; error: AuthError }> {
  const result = await refreshSessionOnce();
  if (!result.ok && isInvalidSessionError(result.error)) endSession(true);
  return result;
}
function resetFileSession() {
  dictation?.cancel();
  dictationDesktop?.clearActive();
  rtcScope = null;
  fileSessionEpoch += 1;
  fileRuntime?.cancelAll();
}
async function currentUser(token: string): Promise<{ kind: 'ok'; user: AuthUser } | { kind: 'unauthorized' } | { kind: 'error'; error: AuthError }> {
  const result = await identityCall('GET', '/v1/users/me', token);
  if (!result.ok) {
    return result.error.status === 401 || result.error.code === 'unauthorized'
      ? { kind: 'unauthorized' } : { kind: 'error', error: result.error };
  }
  const user = asUser(result.body);
  return user ? { kind: 'ok', user } : { kind: 'error', error: invalidResponse().error };
}
async function authMe() {
  if (!tokens) return { ok: true, authenticated: false, expired: false };
  let me = await currentUser(tokens.accessToken);
  if (me.kind === 'unauthorized') {
    const refreshed = await refreshSessionOnce();
    if (!refreshed.ok) {
      if (isInvalidSessionError(refreshed.error)) {
        endSession(false);
        return { ok: true, authenticated: false, expired: true };
      }
      return { ok: false, error: refreshed.error };
    }
    me = await currentUser(tokens!.accessToken);
    if (me.kind === 'unauthorized') {
      endSession(false);
      return { ok: true, authenticated: false, expired: true };
    }
  }
  if (me.kind === 'ok') return { ok: true, authenticated: true, user: me.user };
  return { ok: false, error: me.error };
}
async function authRegister(value: unknown) {
  const input = credentialInput(value, true);
  const result = await identityCall('POST', '/v1/auth/register', null, input);
  if (!result.ok) return result;
  const body = result.body as Record<string, unknown> | null;
  const user = asUser(body?.user);
  return user ? { ok: true, user } : invalidResponse();
}
async function authLogin(value: unknown) {
  const input = credentialInput(value, false);
  const result = await identityCall('POST', '/v1/auth/login', null, {
    username: input.username, password: input.password,
    device: { name: '同频桌面', platform: process.platform },
  });
  if (!result.ok) return result;
  const tokenBody = asTokens(result.body);
  if (!tokenBody) return invalidResponse();
  abortChatRequests();
  closeRealtime();
  resetFileSession();
  agentSession?.reset();
  setTokens(tokenBody.access_token, tokenBody.refresh_token);
  const body = result.body as Record<string, unknown>;
  const user = asUser(body.user);
  agentAccountId = user?.id ?? null;
  dictationDesktop?.syncAccount();
  return user ? { ok: true, user } : invalidResponse();
}
async function authLogout() {
  if (!tokens) return { ok: true };
  let result = await identityCall('POST', '/v1/auth/logout', tokens.accessToken);
  if (!result.ok && result.error.status === 401) {
    const refreshed = await refreshSessionOnce();
    if (!refreshed.ok) {
      if (isInvalidSessionError(refreshed.error)) {
        endSession(false);
        return { ok: true };
      }
      return refreshed;
    }
    result = await identityCall('POST', '/v1/auth/logout', tokens!.accessToken);
  }
  if (result.ok || (!result.ok && result.error.status === 401)) {
    endSession(false);
    return { ok: true };
  }
  return result;
}

function emitToRenderer(channel: string, payload?: unknown) {
  if (window && !window.isDestroyed()) window.webContents.send(channel, payload);
}
function emitAuthExpired() {
  emitToRenderer('auth:expired');
}
function abortChatRequests() {
  for (const controller of chatPending) controller.abort();
  chatPending.clear();
}
function closeRealtime() {
  const connection = realtime;
  realtime = null;
  if (!connection) return;
  if (connection.timer) clearTimeout(connection.timer);
  connection.cancel?.();
  connection.ticketAbort.abort();
  const socket = connection.socket;
  connection.socket = null;
  connection.state = 'closed';
  try {
    socket?.close();
  } catch {
    // The renderer/main lifetime may already be closing the socket.
  }
}
function endSession(emitExpired: boolean) {
  clearAuth();
  abortChatRequests();
  closeRealtime();
  resetFileSession();
  agentSession?.reset();
  if (emitExpired) emitAuthExpired();
}
function cancelRendererOperations() {
  for (const controller of pending.values()) controller.abort();
  pending.clear();
  for (const controller of authPending) controller.abort();
  authPending.clear();
  abortChatRequests();
  closeRealtime();
  resetFileSession();
  agentSession?.reset(true);
}
function realtimeSnapshot(connection: RealtimeConnection): RealtimeConnectResult {
  return {
    connectionId: connection.connectionId,
    state: connection.state,
    ...(connection.error ? { error: connection.error } : {}),
    ...(connection.closeCode !== undefined ? { closeCode: connection.closeCode } : {}),
    ...(connection.closeReason ? { closeReason: connection.closeReason } : {}),
  };
}
function emitRealtimeState(connection: RealtimeConnection) {
  if (realtime !== connection) return;
  emitToRenderer('chat:realtime:state', realtimeSnapshot(connection));
}
function emitRealtimeFrame(connection: RealtimeConnection, frame: string) {
  if (realtime !== connection) return;
  emitToRenderer('chat:realtime:frame', { connectionId: connection.connectionId, frame });
}
async function requestWsTicket(signal: AbortSignal): Promise<{ ok: true; ticket: string } | { ok: false; error: AuthError }> {
  if (!tokens) {
    return { ok: false, error: { code: 'unauthorized', message: 'Authentication required', status: 401 } };
  }
  let result = await identityCall('POST', '/v1/auth/ws-ticket', tokens.accessToken, undefined, signal);
  if (!result.ok && result.error.status === 401) {
    const refreshed = await refreshSessionOnce();
    if (!refreshed.ok) {
      if (isInvalidSessionError(refreshed.error)) endSession(true);
      return refreshed;
    }
    if (!tokens) {
      return { ok: false, error: { code: 'unauthorized', message: 'Authentication required', status: 401 } };
    }
    result = await identityCall('POST', '/v1/auth/ws-ticket', tokens.accessToken, undefined, signal);
  }
  if (!result.ok) {
    if (result.error.status === 401) endSession(true);
    return result;
  }
  const body = result.body as Record<string, unknown> | null;
  if (!body || typeof body.ticket !== 'string' || body.ticket.length === 0 || body.ticket.length > 4096) {
    return invalidResponse();
  }
  return { ok: true, ticket: body.ticket };
}
function realtimeUrl(ticket: string): string {
  const endpoint = new URL(endpoints.realtime);
  if (endpoint.protocol !== 'http:' || endpoint.username || endpoint.password ||
      endpoint.pathname !== '/' || endpoint.search || endpoint.hash) {
    throw new Error('Invalid realtime endpoint');
  }
  return `ws://${endpoint.host}/ws?ticket=${encodeURIComponent(ticket)}`;
}
async function openRealtimeConnection(): Promise<RealtimeConnectResult> {
  if (realtime) {
    if (realtime.state === 'open' || realtime.state === 'connecting') return realtimeSnapshot(realtime);
    closeRealtime();
  }
  // Local renderer/WS correlation handle: CSPRNG hex, not a Snowflake entity
  // ID and never sent to the services.
  const connectionId = randomBytes(16).toString('hex');
  const connection: RealtimeConnection = {
    connectionId,
    socket: null,
    state: 'connecting',
    ticketAbort: new AbortController(),
    settled: false,
  };
  realtime = connection;
  const ticket = await requestWsTicket(connection.ticketAbort.signal);
  if (realtime !== connection) return { connectionId, state: 'closed' };
  if (!ticket.ok) {
    connection.state = 'error';
    connection.error = ticket.error;
    return realtimeSnapshot(connection);
  }
  let url: string;
  try {
    url = realtimeUrl(ticket.ticket);
  } catch {
    connection.state = 'error';
    connection.error = { code: 'invalid_response', message: '实时服务地址无效。', status: 0 };
    return realtimeSnapshot(connection);
  }
  let socket: WebSocket;
  try {
    socket = new WebSocket(url, [WS_SUBPROTOCOL], { maxPayload: MAX_MESSAGE_WIRE_BYTES });
  } catch {
    connection.state = 'error';
    connection.error = { code: 'network_error', message: '无法连接实时服务。', status: 0 };
    return realtimeSnapshot(connection);
  }
  connection.socket = socket;
  return await new Promise<RealtimeConnectResult>(resolve => {
    let finished = false;
    let handshakeProtocolBad = false;
    const finish = (result: RealtimeConnectResult) => {
      if (finished) return;
      finished = true;
      if (connection.timer) clearTimeout(connection.timer);
      resolve(result);
    };
    const fail = (error: AuthError, closeCode?: number, closeReason?: string) => {
      connection.state = 'error';
      connection.error = error;
      if (closeCode !== undefined) connection.closeCode = closeCode;
      if (closeReason) connection.closeReason = closeReason;
      finish(realtimeSnapshot(connection));
    };
    const protocolFail = () => {
      if (connection.protocolFailed) return;
      connection.protocolFailed = true;
      const error: AuthError = {
        code: 'protocol_mismatch',
        message: '当前客户端与服务版本不兼容，请更新后重试。',
        status: 0,
      };
      if (!connection.settled) {
        connection.settled = true;
        fail(error, 1008, 'unsupported_protocol');
      } else if (realtime === connection) {
        connection.state = 'error';
        connection.error = error;
        connection.closeCode = 1008;
        connection.closeReason = 'unsupported_protocol';
        emitRealtimeState(connection);
      }
      // WHATWG WebSocket only allows 1000 or 3000-4999 for client-initiated
      // closes. The terminal protocol state is emitted above (or returned by
      // the pending connect promise); use an allowed close code to tear down.
      try { socket.close(1000, 'unsupported protocol'); } catch { /* close is best effort */ }
    };
    connection.cancel = () => finish({ connectionId, state: 'closed' });
    connection.timer = setTimeout(() => {
      if (connection.settled) return;
      connection.settled = true;
      fail({ code: 'timeout', message: '实时连接超时。', status: 0 });
      try { socket.close(); } catch { /* close is best effort */ }
    }, 10000);
    socket.on('upgrade', response => {
      const selected = response.headers['sec-websocket-protocol'];
      if (typeof selected !== 'string' || selected !== WS_SUBPROTOCOL) {
        handshakeProtocolBad = true;
      }
    });
    socket.on('unexpected-response', (_request, response) => {
      if (connection.settled) {
        response.resume();
        socket.terminate();
        return;
      }
      connection.settled = true;
      const chunks: Buffer[] = [];
      let size = 0;
      response.on('data', (chunk: Buffer) => {
        if (size < 4096) {
          chunks.push(chunk);
          size += chunk.length;
        }
      });
      response.on('end', () => {
        if (finished) {
          socket.terminate();
          return;
        }
        const body = Buffer.concat(chunks).toString('utf8');
        const parsed = parseJson(body);
        const serverError = parsed && typeof parsed === 'object'
          ? (parsed as { error?: { code?: unknown } }).error
          : null;
        const code = serverError && typeof serverError.code === 'string' ? serverError.code : '';
        connection.protocolFailed = true;
        if (response.statusCode === 400 && code === 'unsupported_protocol') {
          fail({
            code: 'protocol_mismatch',
            message: '当前客户端与服务版本不兼容，请更新后重试。',
            status: 0,
          }, 1008, 'unsupported_protocol');
        } else if (response.statusCode === 401) {
          fail({ code: 'unauthorized', message: '实时连接未授权。', status: 401 }, 4401, 'unauthorized');
        } else {
          fail({
            code: 'network_error',
            message: '无法连接实时服务。',
            status: response.statusCode ?? 0,
          });
        }
        socket.terminate();
      });
      response.on('error', () => {
        if (!finished) {
          connection.protocolFailed = true;
          fail({ code: 'network_error', message: '无法连接实时服务。', status: 0 });
        }
        socket.terminate();
      });
    });
    socket.on('open', () => {
      if (connection.settled || realtime !== connection) return;
      if (socket.protocol !== WS_SUBPROTOCOL) {
        protocolFail();
        return;
      }
    });
    socket.on('error', () => {
      if (connection.settled) return;
      if (handshakeProtocolBad) {
        protocolFail();
        return;
      }
      connection.settled = true;
      fail({ code: 'network_error', message: '无法连接实时服务。', status: 0 });
    });
    socket.on('close', (code, reason) => {
      if (connection.protocolFailed) {
        connection.socket = null;
        if (realtime === connection) realtime = null;
        return;
      }
      const closeCode = typeof code === 'number' ? code : 1006;
      const closeReason = Buffer.isBuffer(reason) ? reason.toString('utf8').slice(0, 200) : '';
      if (!connection.settled) {
        connection.settled = true;
        fail(
          { code: closeCode === 4401 ? 'unauthorized' : 'realtime_closed', message: '实时连接已关闭。', status: 0 },
          closeCode,
          closeReason,
        );
        return;
      }
      if (realtime !== connection) return;
      connection.state = 'closed';
      connection.closeCode = closeCode;
      connection.closeReason = closeReason;
      connection.socket = null;
      emitRealtimeState(connection);
    });
    socket.on('message', (data, isBinary) => {
      if (realtime !== connection) return;
      if (isBinary) {
        protocolFail();
        return;
      }
      const text = rawDataText(data);
      if (Buffer.byteLength(text, 'utf8') > MAX_MESSAGE_WIRE_BYTES) {
        connection.closeCode = 1009;
        connection.closeReason = 'frame_too_large';
        try { socket.close(1009, 'frame too large'); } catch { /* close is best effort */ }
        return;
      }
      const frame = parseServerFrame(text);
      if (!frame) {
        protocolFail();
        return;
      }
      if (!connection.settled) {
        if (frame.type !== 'connection.ready') {
          protocolFail();
          return;
        }
        connection.settled = true;
        connection.state = 'open';
        finish(realtimeSnapshot(connection));
      }
      emitRealtimeFrame(connection, text);
    });
  });
}
async function chatRequest(value: unknown, signal?: AbortSignal) {
  let target;
  try {
    target = validateChatRequest(value);
  } catch {
    return { ok: false, error: { code: 'invalid_request', message: 'Invalid chat request', status: 400 } };
  }
  return authenticatedChatTarget(target, signal);
}

async function authenticatedChatTarget(target: ReturnType<typeof validateChatRequest>, signal?: AbortSignal) {
  if (!tokens) {
    return { ok: false, error: { code: 'unauthorized', message: 'Authentication required', status: 401 } };
  }
  const controller = new AbortController();
  const abort = () => controller.abort();
  if (signal?.aborted) abort();
  else signal?.addEventListener('abort', abort, { once: true });
  chatPending.add(controller);
  try {
    for (let attempt = 0; attempt < 2; attempt += 1) {
      if (!tokens) return { ok: false, error: { code: 'unauthorized', message: 'Authentication required', status: 401 } };
      const result = await sendChatRequest(endpoints, target, tokens.accessToken, controller.signal);
      if (result.ok) return result;
      const error = result.error;
      if (!error) {
        return { ok: false, error: { code: 'invalid_response', message: '服务返回了非预期响应。', status: 0 } };
      }
      if (error.status !== 401 || attempt === 1) {
        if (error.status === 401) endSession(true);
        return result;
      }
      const refreshed = await refreshSessionOnce();
      if (!refreshed.ok) {
        if (isInvalidSessionError(refreshed.error)) endSession(true);
        return refreshed;
      }
    }
    return { ok: false, error: { code: 'unauthorized', message: 'Authentication required', status: 401 } };
  } finally {
    signal?.removeEventListener('abort', abort);
    chatPending.delete(controller);
  }
}

async function authorizeRtc(event: IpcMainInvokeEvent, args: unknown[], screen = false) {
  assertTrusted(event, args, 2);
  const [callId, purpose] = args;
  const fail = (code: string, message: string, status: number) => ({ ok: false as const, error: { code, message, status } });
  if (!isSnowflakeId(callId) || (purpose !== 'connect' && purpose !== 'microphone' && purpose !== 'camera' && purpose !== 'speaker' &&
      !(screen && purpose === 'screen_share'))) {
    return fail('invalid_request', '无效的通话请求。', 400);
  }
  if (!rtcOrigins.length || !tokens) return fail('rtc_unavailable', '通话服务不可用。', 503);
  const existing = rtcScope;
  if ((existing && existing.callId !== callId) || (purpose !== 'connect' && !existing?.connected)) {
    return fail('rtc_scope_invalid', '当前通话无法获取权限。', 403);
  }
  const scope: RtcScope = existing ?? { callId, connected: false, micUntil: 0, cameraUntil: 0 };
  rtcScope = scope;
  const epoch = fileSessionEpoch;
  const result = await authenticatedChatTarget(rtcAuthorizationTarget(callId));
  if (rtcScope !== scope || fileSessionEpoch !== epoch) return fail('cancelled', '通话已结束。', 409);
  assertTrusted(event, args, 2);
  if (!result.ok) {
    if (!scope.connected) rtcScope = null;
    return result;
  }
  const media = parseRtcAuthorization(result.data, rtcOrigins);
  if (!media) {
    if (!scope.connected) rtcScope = null;
    return fail('invalid_response', '媒体授权不可用。', 503);
  }
  if (purpose !== 'connect') {
    if (!rtcGrantAllows(media.token, purpose)) return fail('rtc_source_forbidden', '当前通话不允许此采集来源。', 403);
    if (purpose === 'microphone') {
      dictation?.cancel();
      scope.micUntil = performance.now() + 5_000;
    }
    if (purpose === 'camera') scope.cameraUntil = performance.now() + 5_000;
    if (purpose === 'speaker') scope.speakerAllowed = true;
    return { ok: true as const, data: null };
  }
  scope.connected = true;
  return { ok: true as const, data: media };
}

async function listRtcDisplaySources(event: IpcMainInvokeEvent, args: unknown[]) {
  assertTrusted(event, args, 1);
  const scope = rtcScope;
  const authorization = await authorizeRtc(event, [args[0], 'screen_share'], true);
  if (!authorization.ok || !scope || rtcScope !== scope) return [];
  const sources = await desktopCapturer.getSources({ types: ['window', 'screen'], thumbnailSize: { width: 0, height: 0 } });
  assertTrusted(event, args, 1);
  if (rtcScope !== scope) return [];
  scope.choices = { values: sources, until: performance.now() + 60_000 };
  return sources.map(source => ({ id: source.id, name: source.name }));
}

async function prepareRtcDisplay(event: IpcMainInvokeEvent, args: unknown[]) {
  assertTrusted(event, args, 2);
  const [callId, sourceId] = args;
  const scope = rtcScope;
  const choices = scope?.choices;
  if (!scope || scope.callId !== callId || !choices || choices.until <= performance.now() || typeof sourceId !== 'string') return false;
  const source = choices.values.find(choice => choice.id === sourceId);
  if (!source) return false;
  const authorization = await authorizeRtc(event, [callId, 'screen_share'], true);
  if (!authorization.ok || rtcScope !== scope || scope.choices !== choices || choices.until <= performance.now()) return false;
  scope.choices = undefined;
  scope.display = { source, until: performance.now() + 5_000 };
  return true;
}

fileRuntime = new FilesRuntime({
  endpoint: filesEndpoint,
  collaborationEndpoint: endpoints.collaboration,
  socialEndpoint: endpoints.social,
  getSession: currentFileSession,
  refreshSession: refreshForFiles,
  emitUpload: (event: unknown) => emitToRenderer('files:upload', event),
  dialogApi: dialog,
  getWindow: () => window,
});

function assertTrusted(event: IpcMainInvokeEvent, args: unknown[], count: number) {
  const frame = event.senderFrame;
  if (!window || window.isDestroyed() || event.sender !== window.webContents ||
      !frame || frame !== event.sender.mainFrame || frame.url.split('#')[0] !== trustedURL || args.length !== count) {
    throw new Error('Unauthorized desktop operation');
  }
}

function registerIPC() {
  ipcMain.handle('dictation:available', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return Boolean(dictation?.available);
  });
  ipcMain.handle('dictation:preferences:get', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return dictationDesktop?.status() ?? null;
  });
  ipcMain.handle('dictation:preferences:set', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return dictationDesktop ? dictationDesktop.save(args[0]) : 'unavailable';
  });
  ipcMain.handle('dictation:hotkey:clear', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    dictationDesktop?.releaseLocal();
  });
  for (const action of ['start', 'stop', 'cancel', 'copy', 'discard'] as const) {
    ipcMain.handle(`dictation:${action}`, (event, ...args: unknown[]) => {
      assertTrusted(event, args, 1);
      const [id] = args;
      if (typeof id !== 'string' || !/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(id)) {
        throw new Error('Invalid dictation session');
      }
      const owner = { id, contents: event.sender };
      if (action === 'start') {
        if (!BrowserWindow.fromWebContents(event.sender)?.isFocused()) return 'not_focused';
        if (!dictationDesktop?.preferences.consent) return 'consent_required';
        return dictation ? dictation.start(owner) : 'unavailable';
      }
      if (action === 'stop') dictation?.stop(owner);
      if (action === 'cancel' || action === 'discard') dictation?.cancel(owner);
      if (action === 'copy') return dictation?.copy(owner) ?? false;
    });
  }
  ipcMain.handle('rtc:available', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return rtcOrigins.length > 0;
  });
  ipcMain.handle('rtc:authorize', (event, ...args: unknown[]) => authorizeRtc(event, args));
  ipcMain.handle('rtc:microphone-state', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 2);
    const [id, enabled] = args;
    const scope = rtcScope;
    if (!scope?.connected || !isSnowflakeId(id) || id !== scope.callId || typeof enabled !== 'boolean') return;
    scope.microphone = enabled;
    if (enabled) dictation?.cancel();
  });
  ipcMain.handle('rtc:list-display-sources', (event, ...args: unknown[]) => listRtcDisplaySources(event, args));
  ipcMain.handle('rtc:prepare-display', (event, ...args: unknown[]) => prepareRtcDisplay(event, args));
  ipcMain.handle('rtc:release', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    if (isSnowflakeId(args[0]) && rtcScope?.callId === args[0]) rtcScope = null;
  });
  const agentOperations: Record<string, [number, (value: unknown) => Promise<unknown>]> = {
    status: [0, () => agentSession!.status()],
    configure: [1, value => agentSession!.configure(value)],
    list: [1, value => agentSession!.list(value)],
    create: [0, () => agentSession!.create()],
    history: [1, value => agentSession!.history(value)],
    remove: [1, value => agentSession!.remove(value)],
    submit: [1, value => agentSession!.submit(value)],
    stop: [1, value => agentSession!.stop(value)],
    openReference: [1, value => agentSession!.openReference(value)],
  };
  for (const [name, [arity, handler]] of Object.entries(agentOperations)) {
    ipcMain.handle(`agent:${name}`, (event, ...args: unknown[]) => {
      assertTrusted(event, args, arity);
      return agentResult(() => handler(args[0]));
    });
  }
  ipcMain.handle('desktop:info', (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return { version: app.getVersion(), electronVersion: process.versions.electron, chromiumVersion: process.versions.chrome, platform: process.platform, packaged: app.isPackaged, endpoints };
  });
  ipcMain.handle('desktop:health', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    const id = args[0];
    if (!isServiceId(id)) throw new Error('Invalid service ID');
    const serviceId = id as 'identity' | 'collaboration' | 'realtime' | 'social';
    if (pending.has(serviceId)) return { serviceId, status: 'unavailable', reason: 'busy', checks: {} };
    const controller = new AbortController();
    pending.set(serviceId, controller);
    try { return await requestHealth(endpoints[serviceId], serviceId, controller.signal); }
    finally { pending.delete(serviceId); }
  });
  ipcMain.handle('auth:register', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return authRegister(args[0]);
  });
  ipcMain.handle('auth:login', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return authLogin(args[0]);
  });
  ipcMain.handle('auth:me', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return authMe();
  });
  ipcMain.handle('auth:logout', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return authLogout();
  });
  ipcMain.handle('chat:request', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return chatRequest(args[0]);
  });
  ipcMain.handle('chat:realtime:connect', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    return openRealtimeConnection();
  });
  ipcMain.handle('chat:realtime:disconnect', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 0);
    closeRealtime();
    return { ok: true };
  });
  ipcMain.handle('chat:realtime:presenceSubscriptions', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    const input = validatePresenceSubscriptionsInput(args[0]);
    const connection = realtime;
    if (!connection || connection.state !== 'open' || !connection.socket ||
        connection.socket.readyState !== WebSocket.OPEN) {
      return { ok: false, error: { code: 'realtime_not_connected', message: '实时连接未就绪。' } };
    }
    const frame = buildPresenceSubscriptionFrame(input);
    try {
      connection.socket.send(frame);
    } catch {
      return { ok: false, error: { code: 'network_error', message: '无法发送在线状态请求。' } };
    }
    return { ok: true };
  });
  ipcMain.handle('files:pickUpload', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.pickUpload(args[0]);
  });
  ipcMain.handle('files:retryUpload', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.retryUpload(args[0]);
  });
  ipcMain.handle('files:cancelUpload', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    if (validateCancelUploadInput(args[0]) === null) throw new Error('Invalid file operation');
    return fileRuntime!.cancelFileUpload(args[0]);
  });
  ipcMain.handle('files:readMetadata', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.readFileMetadata(args[0]);
  });
  ipcMain.handle('files:listStickerPacks', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.listStickerPacks(args[0]);
  });
  ipcMain.handle('files:readImage', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.readImage(args[0]);
  });
  ipcMain.handle('files:readVideo', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.readVideo(args[0]);
  });
  ipcMain.handle('files:saveFile', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    return fileRuntime!.saveFile(args[0]);
  });
  ipcMain.handle('files:cancelOperation', async (event, ...args: unknown[]) => {
    assertTrusted(event, args, 1);
    if (!isHandle(args[0])) throw new Error('Invalid file operation');
    return fileRuntime!.cancelFileOperation(args[0]);
  });
  for (const action of ['minimize', 'toggleMaximize', 'close'] as const) {
    ipcMain.handle(`desktop:${action}`, (event, ...args: unknown[]) => {
      assertTrusted(event, args, 0);
      if (action === 'minimize') window!.minimize();
      if (action === 'toggleMaximize') {
        if (window!.isMaximized()) window!.unmaximize(); else window!.maximize();
        return window!.isMaximized();
      }
      if (action === 'close') window!.close();
    });
  }
}

async function warmRtcEngine(owner: BrowserWindow) {
  const warmer = new BrowserWindow({ show: false, webPreferences: {
    partition: 'rtc-engine-startup', sandbox: true, contextIsolation: true, nodeIntegration: false, webSecurity: true,
  } });
  const contents = warmer.webContents;
  contents.session.setPermissionRequestHandler((_sender, _permission, callback) => callback(false));
  contents.session.setPermissionCheckHandler(() => false);
  contents.setWindowOpenHandler(() => ({ action: 'deny' }));
  contents.on('will-navigate', event => event.preventDefault());
  contents.on('will-redirect', event => event.preventDefault());
  contents.on('will-attach-webview', event => event.preventDefault());
  const stop = () => { if (!warmer.isDestroyed()) warmer.destroy(); };
  const timeout = setTimeout(stop, 5_000);
  owner.once('closed', stop);
  try {
    performance.mark('rtc-warmup-start');
    await warmer.loadURL('about:blank');
    await contents.executeJavaScript(`(() => {
      const pc = new RTCPeerConnection({ iceServers: [], iceTransportPolicy: 'relay' });
      pc.close();
    })()`);
    performance.mark('rtc-warmup-ready');
  } finally {
    clearTimeout(timeout);
    owner.off('closed', stop);
    stop();
  }
}

function createWindow() {
  window = new BrowserWindow({
    width: 1280, height: 800, minWidth: 960, minHeight: 640, frame: false,
    backgroundColor: '#F5F7FA', title: '同频',
    icon: path.join(__dirname, '../assets/icon.ico'),
    webPreferences: {
      preload: path.join(__dirname, 'preload.cjs'),
      nodeIntegration: false, contextIsolation: true, sandbox: true, webSecurity: true,
      spellcheck: false,
    },
  });
  const contents = window.webContents;
  const allowedMedia = rtcOrigins.flatMap(origin => [origin, origin.replace(/^wss:/, 'https:')]);
  const connect = [ ...(devURL ? ["'self'"] : []), ...allowedMedia ].join(' ') || "'none'";
  if (app.isPackaged && rtcOrigins.length && !rtcFileProtocolInstalled) {
    // The built document also carries a restrictive CSP for standalone/dev use.
    // Set its connect directive before Chromium parses it, using the same process-owned origins as the header.
    contents.session.protocol.handle('file', async request => {
      if (request.method !== 'GET' || request.url.split('#')[0] !== trustedURL) {
        return net.fetch(request, { bypassCustomProtocolHandlers: true });
      }
      const html = await readFile(rendererPath, 'utf8');
      return new Response(html.replace("connect-src 'self';", `connect-src ${connect};`), {
        headers: { 'Content-Type': 'text/html; charset=utf-8' },
      });
    });
    rtcFileProtocolInstalled = true;
  }
  contents.setWindowOpenHandler(() => ({ action: 'deny' }));
  contents.on('will-navigate', event => event.preventDefault());
  contents.on('will-redirect', event => event.preventDefault());
  contents.on('will-attach-webview', event => event.preventDefault());
  contents.on('did-start-navigation', (_event, _url, isInPlace, isMainFrame) => {
    if (isMainFrame && !isInPlace) cancelRendererOperations();
  });
  const mayCapture = (kind: string | undefined) => window?.webContents === contents && Boolean(tokens && rtcScope?.connected && (
    (kind === 'audio' && rtcScope.micUntil > performance.now()) || (kind === 'video' && rtcScope.cameraUntil > performance.now())));
  const mayRequestDisplay = (details: { isMainFrame?: boolean; requestingUrl?: string }) =>
    window?.webContents === contents && details.isMainFrame === true &&
    details.requestingUrl?.split('#')[0] === trustedURL &&
    Boolean(tokens && rtcScope?.connected && rtcScope.display && rtcScope.display.until > performance.now());
  const maySelectSpeaker = (details: { isMainFrame?: boolean; requestingUrl?: string }) =>
    window?.webContents === contents && Boolean(tokens && rtcScope?.connected && rtcScope.speakerAllowed) &&
    isTrustedSpeakerRequest(details, trustedURL);
  contents.session.setPermissionRequestHandler((requestContents, permission, callback, details) => {
    const types = 'mediaTypes' in details ? details.mediaTypes : undefined;
    if (permission === 'display-capture') {
      callback(requestContents === contents && mayRequestDisplay(details) && types?.length === 1 && types[0] === 'video');
      return;
    }
    if (permission === 'speaker-selection') {
      callback(requestContents === contents && maySelectSpeaker(details));
      return;
    }
    callback(requestContents === contents && mayCapture(types?.[0]) &&
      isTrustedCaptureRequest(permission, details, trustedURL, types, types?.[0]));
  });
  contents.session.setPermissionCheckHandler((requestContents, permission, _origin, details) => {
    if (requestContents !== contents || details.embeddingOrigin) return false;
    if (permission === 'display-capture') return mayRequestDisplay(details);
    if (permission === 'speaker-selection') return maySelectSpeaker(details);
    return mayCapture(details.mediaType) && isTrustedCaptureRequest(permission, details, trustedURL, [details.mediaType], details.mediaType);
  });
  contents.session.setDisplayMediaRequestHandler((request, callback) => {
    const scope = rtcScope;
    const display = scope?.display;
    if (!scope || !display || display.until <= performance.now() || !tokens || window?.webContents !== contents ||
        request.frame !== contents.mainFrame || !isTrustedDisplayRequest(request, trustedURL)) {
      callback(null);
      return;
    }
    scope.display = undefined;
    callback({ video: display.source });
  });
  contents.session.webRequest.onHeadersReceived((details, callback) => {
    callback({ responseHeaders: { ...details.responseHeaders,
      // Exact react-remove-scroll-bar 2.3.9 CSS, body margin/padding/gap all zero.
      // Unit + Electron tests fail on source/hash/layout changes; no general inline styles.
      'Content-Security-Policy': [`default-src 'none'; script-src 'self'; style-src 'self' 'sha256-nzTgYzXYDNe6BAHiiI7NNlfK8n/auuOAhh2t92YvuXo='; img-src 'self' data: blob:; media-src blob:; font-src 'self'; connect-src ${connect}; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'`],
    } });
  });
  window.on('closed', () => {
    cancelRendererOperations();
    clearAuth();
    window = null;
  });
  window.on('close', event => {
    if (!dictationDesktop?.keepOpen) return;
    event.preventDefault();
    dictation?.cancel();
    dictationDesktop.clearActive();
    window?.hide();
  });
  if (process.platform === 'win32' && rtcOrigins.length) {
    const owner = window;
    contents.once('did-finish-load', () => {
      if (!owner.isDestroyed()) void warmRtcEngine(owner).catch(() => { performance.mark('rtc-warmup-failed'); });
    });
  }
  if (devURL) void window.loadURL(devURL); else void window.loadFile(rendererPath);
}

void app.whenReady().then(() => {
  if (process.platform === 'win32') {
    dictation = new DictationSession(
      dictationEndpoint(process.env.SYNCWAVE_DICTATION_URL),
      () => tokens ? {
        token: tokens.accessToken, epoch: fileSessionEpoch,
        audioBusy: Boolean(rtcScope?.microphone || (rtcScope && rtcScope.micUntil > performance.now())),
      } : undefined,
      rendererPath, devURL,
    );
    dictationDesktop = new DictationDesktop({
      session: dictation, trustedUrl: trustedURL,
      binary: app.isPackaged
        ? path.join(process.resourcesPath, 'app.asar.unpacked', 'dist-electron', 'syncwave-dictation-native.exe')
        : path.join(__dirname, 'syncwave-dictation-native.exe'),
      owner: () => window,
      scope: () => tokens ? agentAccountId ?? undefined : undefined,
    });
    const endCapture = () => { dictation?.cancel(); dictationDesktop?.clearActive(); };
    powerMonitor.on('lock-screen', endCapture);
    powerMonitor.on('suspend', endCapture);
  }
  agentSession = new AgentSession({
    root: path.join(app.getPath('userData'), 'agent'),
    executable: !app.isPackaged && process.env.SYNCWAVE_AGENT_RUNTIME_PATH
      ? process.env.SYNCWAVE_AGENT_RUNTIME_PATH
      : path.join(process.resourcesPath, 'agent-runtime', CODEX_RUNTIME_NAME),
    scope: () => tokens && agentAccountId ? { accountId: agentAccountId, epoch: fileSessionEpoch } : null,
    emit: event => emitToRenderer('agent:run', event),
    audit: createAgentAudit(path.join(app.getPath('userData'), 'agent-audit.jsonl')),
    read: async (selection, signal) => {
      const result = await chatRequest({ method: 'POST', path: '/v1/messages/by-seq',
        body: { room_id: selection.roomId, seqs: selection.sequences } }, signal);
      if (!result.ok) throw new Error('agent_source_unavailable');
      return result.data;
    },
  });
  registerIPC();
  createWindow();
});
app.on('window-all-closed', () => app.quit());
app.on('before-quit', () => {
  dictationDesktop?.close();
  cancelRendererOperations();
  clearAuth();
});
