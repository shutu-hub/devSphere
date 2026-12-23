export const CONNECT_TIMEOUT_MS = 10000;
export const MAX_RECONNECT_ATTEMPTS = 6;
export const RECONNECT_BASES = [1000, 2000, 4000, 8000, 16000, 30000] as const;
const TERMINAL_CLOSE_CODES = new Set([1008, 4401]);

export type ConnectionStatus = 'idle' | 'connecting' | 'open' | 'reconnecting' | 'offline' | 'terminal';

export type ConnectionState = {
  status: ConnectionStatus;
  generation: number;
  attempt: number;
  waitMs: number | null;
  terminalCode: number | null;
};

export function initialConnection(generation: number): ConnectionState {
  return { status: 'idle', generation, attempt: 0, waitMs: null, terminalCode: null };
}

export function reconnectDelay(attempt: number, random: number = Math.random()): number {
  const base = RECONNECT_BASES[Math.min(Math.max(attempt, 0), RECONNECT_BASES.length - 1)];
  const jitter = Math.min(1, Math.max(0, random));
  return Math.round(base * (0.8 + jitter * 0.4));
}

export function connectionOpened(state: ConnectionState, generation: number): ConnectionState {
  if (state.generation !== generation) return state;
  return { ...state, status: 'open', attempt: 0, waitMs: null, terminalCode: null };
}

export function connectionClosed(
  state: ConnectionState,
  generation: number,
  closeCode: number,
  random: number = Math.random(),
): ConnectionState {
  if (state.generation !== generation) return state;
  if (TERMINAL_CLOSE_CODES.has(closeCode)) {
    return { ...state, status: 'terminal', waitMs: null, terminalCode: closeCode };
  }
  if (state.attempt >= MAX_RECONNECT_ATTEMPTS) {
    return { ...state, status: 'offline', waitMs: null, terminalCode: null };
  }
  return {
    ...state,
    status: 'reconnecting',
    attempt: state.attempt + 1,
    waitMs: reconnectDelay(state.attempt, random),
    terminalCode: null,
  };
}

export function manualReconnect(state: ConnectionState, generation: number): ConnectionState {
  if (state.generation !== generation || (state.status !== 'offline' && state.status !== 'reconnecting')) return state;
  return { ...state, status: 'connecting', attempt: 0, waitMs: null, terminalCode: null };
}

export function stopConnection(state: ConnectionState, generation: number): ConnectionState {
  if (state.generation !== generation) return state;
  return initialConnection(state.generation + 1);
}

export function nextGeneration(state: ConnectionState): ConnectionState {
  return initialConnection(state.generation + 1);
}

export function isProtocolBlocked(state: ConnectionState): boolean {
  return state.status === 'terminal' && state.terminalCode === 1008;
}
