import {
  isFileMessageContentType,
  isMessageContentType,
  parseFileMessageContent,
  type MessageContentType,
} from '../../../shared/lib/file-content.ts';
import { isSnowflakeId } from '../../../shared/lib/snowflake-id.ts';
import { isRetryableSendErrorCode } from '../../../shared/realtime/protocol.ts';

export type PendingStatus = 'sending' | 'acked' | 'unknown' | 'failed';

export type PendingAck = {
  messageId: string;
  createdAt: string;
};

export type PendingRecord = {
  accountId: string;
  roomId: string;
  clientMsgId: string;
  content: string;
  contentType: MessageContentType;
  createdAt: string;
  status: PendingStatus;
  ack: PendingAck | null;
  errorCode?: string;
  errorMessage?: string;
};

export type PendingState = {
  accountId: string;
  generation: number;
  records: Record<string, PendingRecord>;
};

export type PendingInput = {
  roomId: string;
  clientMsgId: string;
  content: string;
  contentType?: MessageContentType;
  createdAt: string;
};

export function createPendingSession(accountId: string, generation: number): PendingState {
  return { accountId, generation, records: {} };
}

export function isRetryableSendFailure(error: { code: string; status: number; retryable?: boolean }): boolean {
  if (error.retryable === true) return true;
  if (error.retryable === false) return false;
  if (isRetryableSendErrorCode(error.code)) return true;
  if (error.code === 'unauthorized' || error.code === 'invalid_refresh_token') return true;
  if (error.status === 0) return true;
  if (error.status >= 500) return true;
  if (error.status === 408 || error.status === 425 || error.status === 429) return true;
  return !(error.status >= 400 && error.status < 500);
}

export function pendingKey(roomId: string, clientMsgId: string): string {
  return `${roomId}\u0000${clientMsgId}`;
}

function validGeneration(state: PendingState, generation: number) {
  return state.generation === generation;
}

export function createPending(state: PendingState, generation: number, input: PendingInput): PendingState {
  if (!validGeneration(state, generation)) return state;
  const key = pendingKey(input.roomId, input.clientMsgId);
  if (state.records[key]) return state;
  return {
    ...state,
    records: {
      ...state.records,
      [key]: {
        accountId: state.accountId,
        roomId: input.roomId,
        clientMsgId: input.clientMsgId,
        content: input.content,
        contentType: input.contentType ?? 'text/plain',
        createdAt: input.createdAt,
        status: 'sending',
        ack: null,
      },
    },
  };
}

function updateRecord(
  state: PendingState,
  generation: number,
  roomId: string,
  clientMsgId: string,
  update: (record: PendingRecord) => PendingRecord | null,
): PendingState {
  if (!validGeneration(state, generation)) return state;
  const key = pendingKey(roomId, clientMsgId);
  const record = state.records[key];
  if (!record) return state;
  const next = update(record);
  if (!next) return state;
  return { ...state, records: { ...state.records, [key]: next } };
}

export function applyPendingAck(
  state: PendingState,
  generation: number,
  roomId: string,
  clientMsgId: string,
  ack: PendingAck,
): PendingState {
  return updateRecord(state, generation, roomId, clientMsgId, record => {
    if (record.status === 'failed') return null;
    if (record.status === 'acked' && record.ack && record.ack.messageId !== ack.messageId) {
      return null;
    }
    return { ...record, status: 'acked', ack, errorCode: undefined, errorMessage: undefined };
  });
}

export function markPendingUnknown(
  state: PendingState,
  generation: number,
  roomId: string,
  clientMsgId: string,
  errorCode: string,
  errorMessage: string,
): PendingState {
  return updateRecord(state, generation, roomId, clientMsgId, record => {
    if (record.status !== 'sending') return null;
    return { ...record, status: 'unknown', errorCode, errorMessage };
  });
}

export function markPendingFailed(
  state: PendingState,
  generation: number,
  roomId: string,
  clientMsgId: string,
  errorCode: string,
  errorMessage: string,
  terminal = false,
): PendingState {
  return updateRecord(state, generation, roomId, clientMsgId, record => {
    if (record.status !== 'sending' && (!terminal || record.status === 'failed')) return null;
    return { ...record, status: 'failed', errorCode, errorMessage };
  });
}

export function beginPendingRetry(
  state: PendingState,
  generation: number,
  roomId: string,
  clientMsgId: string,
): PendingState {
  return updateRecord(state, generation, roomId, clientMsgId, record => {
    if (record.status !== 'unknown') return null;
    return { ...record, status: 'sending', errorCode: undefined, errorMessage: undefined };
  });
}

export function removePending(
  state: PendingState,
  generation: number,
  roomId: string,
  clientMsgId: string,
): PendingState {
  if (!validGeneration(state, generation)) return state;
  const key = pendingKey(roomId, clientMsgId);
  const record = state.records[key];
  if (!record || (record.status !== 'unknown' && record.status !== 'failed')) return state;
  const records = { ...state.records };
  delete records[key];
  return { ...state, records };
}

export function reconcilePendingOfficial(
  state: PendingState,
  generation: number,
  message: { room_id: string; client_msg_id: string; sender_id: string; message_id: string },
): PendingState {
  if (!validGeneration(state, generation) || message.sender_id !== state.accountId) return state;
  const key = pendingKey(message.room_id, message.client_msg_id);
  const record = state.records[key];
  if (!record) return state;
  if (record.status === 'acked' && record.ack && record.ack.messageId !== message.message_id) return state;
  const records = { ...state.records };
  delete records[key];
  return { ...state, records };
}

type StoredPendingRecord = PendingRecord & { ack?: unknown };

function unconfirmedAckRecord(record: PendingRecord): PendingRecord {
  if (record.status === 'failed') return { ...record, ack: null };
  return {
    ...record,
    ack: null,
    status: 'unknown',
    errorCode: 'unconfirmed',
    errorMessage: '结果待确认。',
  };
}

function normalizeStoredAck(record: PendingRecord): { record: PendingRecord; changed: boolean } {
  const raw = (record as StoredPendingRecord).ack;
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    const ack = raw as Record<string, unknown>;
    const validShape = Object.keys(ack).length === 2 &&
      Object.keys(ack).every(key => key === 'messageId' || key === 'createdAt') &&
      isSnowflakeId(ack.messageId) &&
      typeof ack.createdAt === 'string' && ack.createdAt.length > 0;
    if (validShape) return { record, changed: false };
  }
  return {
    record: unconfirmedAckRecord(record),
    changed: record.status !== 'failed' || raw !== null,
  };
}

export function recoverPending(
  accountId: string,
  generation: number,
  records: PendingRecord[],
): { state: PendingState; changed: PendingRecord[] } {
  const next: Record<string, PendingRecord> = {};
  const changed: PendingRecord[] = [];
  for (const record of records) {
    if (record.accountId !== accountId) continue;
    const key = pendingKey(record.roomId, record.clientMsgId);
    const raw = record as PendingRecord & { contentType?: unknown };
    let normalized: PendingRecord = record;
    let differs = false;
    if (!isMessageContentType(raw.contentType)) {
      normalized = {
        ...record,
        contentType: 'text/plain',
        content: '',
        status: 'failed',
        errorCode: 'invalid_content_type',
        errorMessage: '消息内容格式不正确。',
      };
      differs = true;
    } else if (isFileMessageContentType(raw.contentType) && !parseFileMessageContent(record.content).ok) {
      normalized = {
        ...record,
        status: 'failed',
        errorCode: 'invalid_content',
        errorMessage: '消息内容格式不正确。',
      };
      differs = true;
    }
    const ack = normalizeStoredAck(normalized);
    if (ack.changed) {
      normalized = ack.record;
      differs = true;
    }
    if (normalized.status === 'sending') {
      normalized = {
        ...normalized,
        status: 'unknown' as const,
        errorCode: 'unconfirmed',
        errorMessage: '结果待确认。',
      };
      differs = true;
    }
    if (differs) {
      changed.push(normalized);
    }
    next[key] = normalized;
  }
  return { state: { accountId, generation, records: next }, changed };
}

export function pendingForRoom(state: PendingState, roomId: string): PendingRecord[] {
  return Object.values(state.records)
    .filter(record => record.roomId === roomId)
    .sort((left, right) => left.createdAt.localeCompare(right.createdAt) || left.clientMsgId.localeCompare(right.clientMsgId));
}
