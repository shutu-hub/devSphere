import { MAX_MESSAGE_CONTENT_BYTES, MAX_MESSAGE_WIRE_BYTES, utf8ByteLength } from '../lib/bytes.ts';
import { compareSnowflakeIds, isOpaqueId, isSnowflakeId } from '../lib/snowflake-id.ts';
import {
  isFileMessageContentType,
  parseFileMessageContent,
} from '../lib/file-content.ts';

export const PROTOCOL_VERSION = 5;
export const WS_SUBPROTOCOL = 'syncwave.ws.v5';

const MESSAGE_OPTION_KEYS = [
  'is_not_notification', 'is_send_msg', 'is_history', 'is_persistent', 'is_offline_push',
  'is_unread_count', 'is_conversation_update', 'is_sender_sync', 'is_not_private',
  'is_sender_conversation_update', 'is_reaction_from_cache',
] as const;
const MESSAGE_METADATA_KEYS = [
  'sender_platform', 'options', 'at_user_id_list', 'at_all', 'attached_info', 'ex',
  'offline_push_info', 'client_format_version',
] as const;

// v5 send acceptance is queue acceptance: these low-cardinality server codes
// mean the request may still succeed with the same client_msg_id/content.
const RETRYABLE_SEND_ERROR_CODES = new Set([
  'message_in_progress',
  'message_queue_unavailable',
  'message_state_unavailable',
  'message_pending_persistence',
  'dependency_unavailable',
  'network_error',
  'timeout',
]);

export function isRetryableSendErrorCode(code: string): boolean {
  return RETRYABLE_SEND_ERROR_CODES.has(code);
}

type JsonObject = Record<string, unknown>;

type OfflinePushInfo = {
  title: string;
  desc: string;
  ex: string;
  ios_push_sound: string;
  ios_badge_count: number;
};

type MessageMetadata = {
  sender_platform: string;
  options: Record<typeof MESSAGE_OPTION_KEYS[number], boolean>;
  at_user_id_list: string[];
  at_all: boolean;
  attached_info: string;
  ex: string;
  offline_push_info: OfflinePushInfo | null;
  client_format_version: number;
};

type MessageIdentity = {
  message_id: string;
  room_id: string;
  sender_id: string;
  client_msg_id: string;
  room_acl_version: number;
};

type MessageWireData = MessageIdentity & {
  content_type: string;
  content: string;
  created_at: string;
  metadata: MessageMetadata;
};

export type MessageCreatedData = MessageWireData & {
  room_seq: number;
  message_version: number;
};

type StreamChunkData = MessageIdentity & {
  room_seq: number;
  start_index: number;
  packets: string[];
  end: boolean;
};

type StreamCompletedData = MessageCreatedData & {
  content_type: 'stream';
  change_cursor: number;
  completed_at: string;
};

export type MessageUpdatedData = {
  message_id: string;
  room_id: string;
  room_seq: number;
  message_version: number;
  change_cursor: number;
  room_acl_version: number;
  recalled_at: string;
  recalled_by: string;
};

const CALL_STATES = ['ringing', 'joining', 'active', 'ended'] as const;
const CALL_SEAT_STATES = ['invited', 'joining', 'joined', 'left', 'declined', 'missed', 'revoked'] as const;
const CALL_MEDIA_STATES = ['connecting', 'connected', 'reconnecting', 'disconnected'] as const;
const CALL_KEYS = ['call_id', 'room_id', 'initiator_user_id', 'media_kind', 'state', 'version', 'room_generation', 'created_at',
  'ring_deadline', 'connected_at', 'ended_at', 'end_reason', 'my_seat'] as const;
const CALL_SEAT_KEYS = ['state', 'on_this_device', 'media_state'] as const;

export type CallView = {
  call_id: string;
  room_id: string;
  initiator_user_id: string;
  media_kind: 'audio' | 'video';
  state: typeof CALL_STATES[number];
  version: number;
  room_generation: number;
  created_at: string;
  ring_deadline: string | null;
  connected_at: string | null;
  ended_at: string | null;
  end_reason: string | null;
  my_seat: {
    state: typeof CALL_SEAT_STATES[number];
    on_this_device: boolean;
    media_state: typeof CALL_MEDIA_STATES[number] | null;
  };
};

export type PresenceStatusData = {
  user_id: string;
  online_platforms: string[];
};

export type ServerFrame =
  | { type: 'connection.ready'; version: 5; connection_id: string; user_id: string; server_time: string }
  | { type: 'message.created'; version: 5; event_id: string; data: MessageCreatedData }
  | { type: 'message.ephemeral'; version: 5; event_id: string; data: MessageWireData }
  | { type: 'message.updated'; version: 5; event_id: string; data: MessageUpdatedData }
  | { type: 'stream.chunk'; version: 5; event_id: string; data: StreamChunkData }
  | { type: 'stream.completed'; version: 5; event_id: string; data: StreamCompletedData }
  | { type: 'call.changed'; version: 5; event_id: string; data: CallView }
  | {
    type: 'presence.snapshot';
    version: 5;
    request_id: string;
    subscriptions: PresenceStatusData[];
    server_time: string;
  }
  | { type: 'presence.updated'; version: 5; event_id: string; data: PresenceStatusData }
  | { type: 'presence.background.updated'; version: 5; request_id: string; background: boolean; server_time: string }
  | {
    type: 'message.accepted';
    version: 5;
    request_id: string;
    client_msg_id: string;
    message_id: string;
    room_id: string;
    created_at: string;
    server_time: string;
  }
  | {
    type: 'read.updated';
    version: 5;
    request_id: string;
    room_id: string;
    user_id: string;
    last_read_seq: number;
    server_time: string;
  }
  | { type: 'error'; version: 5; code: string; message: string; retryable: boolean; request_id?: string }
  | { type: 'pong'; version: 5; request_id?: string };

function isObject(value: unknown): value is JsonObject {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value));
}

function keysAre(value: JsonObject, allowed: readonly string[], required: readonly string[]) {
  const keys = Object.keys(value);
  return keys.every(key => allowed.includes(key)) && required.every(key => Object.hasOwn(value, key));
}

function isPositiveInteger(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 0;
}

function isNonNegativeInteger(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function isText(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0 && value.length <= 4096;
}

function isBoundedText(value: unknown, limit: number): value is string {
  return typeof value === 'string' && value.length <= limit && utf8ByteLength(value) <= limit;
}

const MAX_PRESENCE_TARGETS = 1000;
const MAX_ONLINE_PLATFORMS = 64;

function isPresencePlatform(value: unknown): value is string {
  if (typeof value !== 'string' || value.length === 0) return false;
  return Array.from(value).length <= 32 && utf8ByteLength(value) <= 128;
}

function isPresenceStatus(value: unknown): value is PresenceStatusData {
  if (!isObject(value) || !keysAre(value, ['user_id', 'online_platforms'], ['user_id', 'online_platforms'])) {
    return false;
  }
  if (!isSnowflakeId(value.user_id) || !Array.isArray(value.online_platforms) ||
      value.online_platforms.length > MAX_ONLINE_PLATFORMS ||
      !value.online_platforms.every(isPresencePlatform)) {
    return false;
  }
  return new Set(value.online_platforms).size === value.online_platforms.length;
}

function isOneOf<const T extends readonly string[]>(value: unknown, choices: T): value is T[number] {
  return typeof value === 'string' && choices.includes(value);
}

function isCallTime(value: unknown): value is string {
  return isBoundedText(value, 64) && Number.isFinite(Date.parse(value));
}

export function isCallView(value: unknown): value is CallView {
  if (!isObject(value) || !keysAre(value, CALL_KEYS, CALL_KEYS)) return false;
  const seat = value.my_seat;
  return isSnowflakeId(value.call_id) && isSnowflakeId(value.room_id) && isSnowflakeId(value.initiator_user_id) &&
    (value.media_kind === 'audio' || value.media_kind === 'video') && isOneOf(value.state, CALL_STATES) &&
    isPositiveInteger(value.version) && isNonNegativeInteger(value.room_generation) && isCallTime(value.created_at) &&
    (value.ring_deadline === null || isCallTime(value.ring_deadline)) &&
    (value.connected_at === null || isCallTime(value.connected_at)) &&
    (value.state !== 'active' || value.connected_at !== null) &&
    (value.state === 'ended'
      ? isCallTime(value.ended_at) && isBoundedText(value.end_reason, 48) && value.end_reason.length > 0
      : value.ended_at === null && value.end_reason === null) &&
    isObject(seat) && keysAre(seat, CALL_SEAT_KEYS, CALL_SEAT_KEYS) &&
    isOneOf(seat.state, CALL_SEAT_STATES) && typeof seat.on_this_device === 'boolean' &&
    (seat.media_state === null || isOneOf(seat.media_state, CALL_MEDIA_STATES));
}

export function isCallCursor(value: unknown): value is string {
  return typeof value === 'string' && value.length <= 1024 && /^v5\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/.test(value);
}

function isOfflinePushInfo(value: unknown): value is OfflinePushInfo {
  if (!isObject(value)) return false;
  const keys = ['title', 'desc', 'ex', 'ios_push_sound', 'ios_badge_count'];
  return keysAre(value, keys, keys) && isBoundedText(value.title, 256) &&
    isBoundedText(value.desc, 2048) && isBoundedText(value.ex, 4096) &&
    isBoundedText(value.ios_push_sound, 128) && isNonNegativeInteger(value.ios_badge_count) &&
    value.ios_badge_count <= 1_000_000;
}

function isMessageMetadata(value: unknown): value is MessageMetadata {
  if (!isObject(value) || !keysAre(value, MESSAGE_METADATA_KEYS, MESSAGE_METADATA_KEYS)) return false;
  const { options, at_user_id_list: mentions } = value;
  return isBoundedText(value.sender_platform, 128) && value.sender_platform.length > 0 &&
    Array.from(value.sender_platform).length <= 32 &&
    isObject(options) && keysAre(options, MESSAGE_OPTION_KEYS, MESSAGE_OPTION_KEYS) &&
    MESSAGE_OPTION_KEYS.every(key => typeof options[key] === 'boolean') &&
    Array.isArray(mentions) && mentions.length <= 1000 && mentions.every(isSnowflakeId) &&
    new Set(mentions).size === mentions.length && typeof value.at_all === 'boolean' &&
    isBoundedText(value.attached_info, 4096) && isBoundedText(value.ex, 4096) &&
    (value.offline_push_info === null || isOfflinePushInfo(value.offline_push_info)) &&
    isPositiveInteger(value.client_format_version) && value.client_format_version <= 2_147_483_647;
}

const MESSAGE_IDENTITY_KEYS = ['message_id', 'room_id', 'sender_id', 'client_msg_id', 'room_acl_version'] as const;
const MESSAGE_WIRE_KEYS = [...MESSAGE_IDENTITY_KEYS, 'content_type', 'content', 'created_at', 'metadata'] as const;

function messageIdentity(data: JsonObject): MessageIdentity | null {
  const { message_id, room_id, sender_id, client_msg_id, room_acl_version } = data;
  if (!isSnowflakeId(message_id) || !isSnowflakeId(room_id) || !isSnowflakeId(sender_id) ||
      !isOpaqueId(client_msg_id) || !isPositiveInteger(room_acl_version)) return null;
  return { message_id, room_id, sender_id, client_msg_id, room_acl_version };
}

function isContentTypeToken(value: unknown): value is string {
  return typeof value === 'string' && value.length >= 1 && value.length <= 64 && !/[^A-Za-z0-9_.:/+-]/u.test(value);
}

function messageWireData(data: JsonObject): MessageWireData | null {
  const identity = messageIdentity(data);
  const { content_type, content, created_at, metadata } = data;
  if (!identity || !isContentTypeToken(content_type) || !isBoundedText(content, MAX_MESSAGE_CONTENT_BYTES) ||
      !isText(created_at) || !isMessageMetadata(metadata)) return null;
  if ((isFileMessageContentType(content_type) || content_type === 'voice' || content_type === 'video') &&
      !parseFileMessageContent(content).ok) return null;
  return { ...identity, content_type, content, created_at, metadata };
}

function isCompletedStreamContent(value: string): boolean {
  try {
    const data: unknown = JSON.parse(value);
    if (!isObject(data) || !isContentTypeToken(data.type) || typeof data.content !== 'string' ||
        !Array.isArray(data.packets) || !data.packets.every(packet => typeof packet === 'string') || data.end !== true) return false;
    return JSON.stringify({ type: data.type, content: data.content, packets: data.packets, end: true }) === value;
  } catch {
    return false;
  }
}

export function parseServerFrame(text: string): ServerFrame | null {
  if (typeof text !== 'string' || text.length === 0 || utf8ByteLength(text) > MAX_MESSAGE_WIRE_BYTES) return null;
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (!isObject(value) || value.version !== PROTOCOL_VERSION || typeof value.type !== 'string') return null;

  switch (value.type) {
    case 'presence.snapshot': {
      if (!keysAre(value, ['type', 'version', 'request_id', 'subscriptions', 'server_time'],
        ['request_id', 'subscriptions', 'server_time'])) return null;
      if (!isOpaqueId(value.request_id) || !isText(value.server_time) ||
          !Array.isArray(value.subscriptions) || value.subscriptions.length > MAX_PRESENCE_TARGETS ||
          !value.subscriptions.every(isPresenceStatus)) return null;
      for (let index = 1; index < value.subscriptions.length; index += 1) {
        if (compareSnowflakeIds(value.subscriptions[index - 1].user_id, value.subscriptions[index].user_id) >= 0) {
          return null;
        }
      }
      return {
        type: 'presence.snapshot',
        version: PROTOCOL_VERSION,
        request_id: value.request_id,
        subscriptions: value.subscriptions,
        server_time: value.server_time,
      };
    }
    case 'presence.updated': {
      if (!keysAre(value, ['type', 'version', 'event_id', 'data'], ['event_id', 'data']) ||
          !isSnowflakeId(value.event_id) || !isPresenceStatus(value.data)) return null;
      return {
        type: 'presence.updated',
        version: PROTOCOL_VERSION,
        event_id: value.event_id,
        data: { user_id: value.data.user_id, online_platforms: value.data.online_platforms },
      };
    }
    case 'presence.background.updated': {
      if (!keysAre(value, ['type', 'version', 'request_id', 'background', 'server_time'],
        ['request_id', 'background', 'server_time']) ||
        !isOpaqueId(value.request_id) || typeof value.background !== 'boolean' || !isText(value.server_time)) return null;
      return { type: 'presence.background.updated', version: PROTOCOL_VERSION, request_id: value.request_id,
        background: value.background, server_time: value.server_time };
    }
    case 'call.changed': {
      if (!keysAre(value, ['type', 'version', 'event_id', 'data'], ['event_id', 'data']) ||
          !isSnowflakeId(value.event_id) || !isCallView(value.data)) return null;
      return { type: 'call.changed', version: PROTOCOL_VERSION, event_id: value.event_id, data: value.data };
    }
    case 'connection.ready': {
      if (!keysAre(value, ['type', 'version', 'connection_id', 'user_id', 'server_time'],
        ['connection_id', 'user_id', 'server_time'])) return null;
      if (!isSnowflakeId(value.connection_id) || !isSnowflakeId(value.user_id) || !isText(value.server_time)) return null;
      return {
        type: 'connection.ready',
        version: PROTOCOL_VERSION,
        connection_id: value.connection_id,
        user_id: value.user_id,
        server_time: value.server_time,
      };
    }
    case 'message.ephemeral': {
      if (!keysAre(value, ['type', 'version', 'event_id', 'data'], ['event_id', 'data']) ||
          !isSnowflakeId(value.event_id) || !isObject(value.data) || !keysAre(value.data, MESSAGE_WIRE_KEYS, MESSAGE_WIRE_KEYS)) {
        return null;
      }
      const data = messageWireData(value.data);
      if (!data || data.metadata.options.is_history || data.metadata.options.is_persistent) return null;
      return { type: 'message.ephemeral', version: PROTOCOL_VERSION, event_id: value.event_id, data };
    }
    case 'stream.chunk': {
      const keys = [...MESSAGE_IDENTITY_KEYS, 'room_seq', 'start_index', 'packets', 'end'];
      if (!keysAre(value, ['type', 'version', 'event_id', 'data'], ['event_id', 'data']) ||
          !isSnowflakeId(value.event_id) || !isObject(value.data) || !keysAre(value.data, keys, keys)) return null;
      const identity = messageIdentity(value.data);
      const { room_seq, start_index, packets, end } = value.data;
      if (!identity || !isPositiveInteger(room_seq) || !isNonNegativeInteger(start_index) || !Array.isArray(packets) ||
          packets.length > 256 || !packets.every(packet => typeof packet === 'string') || typeof end !== 'boolean' ||
          (!end && packets.length === 0) ||
          packets.reduce((bytes, packet) => bytes + utf8ByteLength(packet), 0) > MAX_MESSAGE_CONTENT_BYTES) return null;
      return { type: 'stream.chunk', version: PROTOCOL_VERSION, event_id: value.event_id,
        data: { ...identity, room_seq, start_index, packets, end } };
    }
    case 'message.created':
    case 'stream.completed': {
      const keys = value.type === 'message.created'
        ? [...MESSAGE_WIRE_KEYS, 'room_seq', 'message_version']
        : [...MESSAGE_WIRE_KEYS, 'room_seq', 'message_version', 'change_cursor', 'completed_at'];
      if (!keysAre(value, ['type', 'version', 'event_id', 'data'], ['event_id', 'data']) ||
          !isSnowflakeId(value.event_id) || !isObject(value.data) || !keysAre(value.data, keys, keys)) return null;
      const wire = messageWireData(value.data);
      const { room_seq, message_version, change_cursor, completed_at } = value.data;
      if (!wire || wire.content_type === 'typing' || !isPositiveInteger(room_seq) || !isPositiveInteger(message_version)) return null;
      const data = { ...wire, room_seq, message_version };
      if (value.type === 'message.created') {
        return { type: 'message.created', version: PROTOCOL_VERSION, event_id: value.event_id, data };
      }
      if (data.content_type !== 'stream' || !isPositiveInteger(change_cursor) || !isText(completed_at) ||
          !data.metadata.options.is_history || !data.metadata.options.is_persistent ||
          !(Date.parse(completed_at) >= Date.parse(data.created_at)) || !isCompletedStreamContent(data.content)) return null;
      return { type: 'stream.completed', version: PROTOCOL_VERSION, event_id: value.event_id,
        data: { ...data, content_type: 'stream', change_cursor, completed_at } };
    }
    case 'message.updated': {
      if (!keysAre(value, ['type', 'version', 'event_id', 'data'], ['event_id', 'data'])) return null;
      if (!isSnowflakeId(value.event_id) || !isObject(value.data)) return null;
      const data = value.data;
      const keys = ['message_id', 'room_id', 'room_seq', 'message_version', 'change_cursor',
        'room_acl_version', 'recalled_at', 'recalled_by'];
      if (!keysAre(data, keys, keys)) return null;
      if (!isSnowflakeId(data.message_id) || !isSnowflakeId(data.room_id) || !isPositiveInteger(data.room_seq) ||
          !isPositiveInteger(data.message_version) || !isNonNegativeInteger(data.change_cursor) ||
          !isPositiveInteger(data.room_acl_version) || !isText(data.recalled_at) || !isSnowflakeId(data.recalled_by)) {
        return null;
      }
      return {
        type: 'message.updated',
        version: PROTOCOL_VERSION,
        event_id: value.event_id,
        data: {
          message_id: data.message_id,
          room_id: data.room_id,
          room_seq: data.room_seq,
          message_version: data.message_version,
          change_cursor: data.change_cursor,
          room_acl_version: data.room_acl_version,
          recalled_at: data.recalled_at,
          recalled_by: data.recalled_by,
        },
      };
    }
    case 'message.accepted': {
      if (!keysAre(value, [
        'type', 'version', 'request_id', 'client_msg_id', 'message_id', 'room_id', 'created_at', 'server_time',
      ], [
        'request_id', 'client_msg_id', 'message_id', 'room_id', 'created_at', 'server_time',
      ])) return null;
      if (!isSnowflakeId(value.message_id) || !isSnowflakeId(value.room_id) || !isOpaqueId(value.request_id) ||
          !isOpaqueId(value.client_msg_id) || !isText(value.created_at) || !isText(value.server_time)) return null;
      return {
        type: 'message.accepted',
        version: PROTOCOL_VERSION,
        request_id: value.request_id,
        client_msg_id: value.client_msg_id,
        message_id: value.message_id,
        room_id: value.room_id,
        created_at: value.created_at,
        server_time: value.server_time,
      };
    }
    case 'read.updated': {
      if (!keysAre(value, ['type', 'version', 'request_id', 'room_id', 'user_id', 'last_read_seq', 'server_time'],
        ['request_id', 'room_id', 'user_id', 'last_read_seq', 'server_time'])) return null;
      if (!isOpaqueId(value.request_id) || !isSnowflakeId(value.room_id) || !isSnowflakeId(value.user_id) ||
          !isNonNegativeInteger(value.last_read_seq) || !isText(value.server_time)) return null;
      return {
        type: 'read.updated',
        version: PROTOCOL_VERSION,
        request_id: value.request_id,
        room_id: value.room_id,
        user_id: value.user_id,
        last_read_seq: value.last_read_seq,
        server_time: value.server_time,
      };
    }
    case 'error': {
      if (!keysAre(value, ['type', 'version', 'code', 'message', 'retryable', 'request_id'],
        ['code', 'message', 'retryable'])) return null;
      if (!isText(value.code) || !isText(value.message) || typeof value.retryable !== 'boolean' ||
          (value.request_id !== undefined && !isOpaqueId(value.request_id))) return null;
      return {
        type: 'error',
        version: PROTOCOL_VERSION,
        code: value.code,
        message: value.message,
        retryable: value.retryable,
        ...(value.request_id !== undefined ? { request_id: value.request_id } : {}),
      };
    }
    case 'pong': {
      if (!keysAre(value, ['type', 'version', 'request_id'], [])) return null;
      if (value.request_id !== undefined && !isOpaqueId(value.request_id)) return null;
      return {
        type: 'pong',
        version: PROTOCOL_VERSION,
        ...(value.request_id !== undefined ? { request_id: value.request_id } : {}),
      };
    }
    default:
      return null;
  }
}
