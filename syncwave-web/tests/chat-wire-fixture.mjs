import { parseServerFrame, WS_SUBPROTOCOL } from '../src/shared/realtime/protocol.ts';
import { api, bearer } from './chat-helpers.mjs';

export function permutations(events) {
  if (events.length === 0) return [[]];
  return events.flatMap((event, index) =>
    permutations(events.filter((_, other) => index !== other)).map(rest => [event, ...rest]));
}

export function waitForGatewayFrame(socket, matches) {
  return new Promise((resolve, reject) => {
    const timeout = AbortSignal.timeout(12000);
    const listeners = new AbortController();
    const stop = () => listeners.abort();
    timeout.addEventListener('abort', () => { stop(); reject(new Error('Timed out waiting for a realtime frame')); },
      { once: true, signal: listeners.signal });
    socket.addEventListener('close', () => { stop(); reject(new Error('Realtime closed before the expected frame')); },
      { once: true, signal: listeners.signal });
    socket.addEventListener('message', event => {
      const frame = typeof event.data === 'string' ? parseServerFrame(event.data) : null;
      if (!frame || !matches(frame)) return;
      stop();
      resolve({ frame, bytes: Buffer.byteLength(event.data) });
    }, { signal: listeners.signal });
  });
}

export async function openGatewaySocket(endpoint, accessToken) {
  const { ticket } = await api('identity', '/v1/auth/ws-ticket', { method: 'POST', headers: bearer(accessToken) });
  const gateway = new URL('/ws', endpoint);
  gateway.protocol = 'ws:';
  gateway.searchParams.set('ticket', ticket);
  const socket = new WebSocket(gateway, [WS_SUBPROTOCOL]);
  try {
    await waitForGatewayFrame(socket, frame => frame.type === 'connection.ready');
    return socket;
  } catch (error) {
    socket.close();
    throw error;
  }
}
