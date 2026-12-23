import { boundedJsonRequest } from './http-policy.mjs';
import { isOpaqueId, isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';
import { isFileMessageContentType, parseFileMessageContent } from '../src/shared/lib/file-content.ts';
import { MAX_MESSAGE_CONTENT_BYTES, MAX_MESSAGE_WIRE_BYTES } from '../src/shared/lib/bytes.ts';
import { isCallCursor } from '../src/shared/realtime/protocol.ts';

export const CHAT_MAX_REQUEST_BYTES = 65536;
export const CHAT_MAX_RESPONSE_BYTES = 2 * 1024 * 1024;
export const CHAT_DEADLINE_MS = 15000;

// Path parameters use the same strict positive signed-63-bit decimal string
// rule as the renderer; legacy hyphenated ids and out-of-range values never match the route.
const SNOWFLAKE_ID = '([1-9][0-9]{0,18})';
const USERNAME = '[A-Za-z0-9_]{3,32}';
const MAX_QUERY_VALUE = 4096;
const INT64_MAX = 9223372036854775807n;
const NUMERIC_QUERY = new Set(['limit', 'before_seq', 'after_seq', 'expected_epoch', 'expected_acl_version']);
const OPAQUE_QUERY = new Set(['after_change', 'since', 'cursor']);
const MOMENT_VISIBILITIES = new Set(['friends', 'private', 'selected', 'excluded']);
const MOMENT_MEDIA_KINDS = new Set(['image', 'video']);
const MOMENT_CURSOR = /^m1\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/;

function bad(message = 'Invalid chat request') {
  const error = new Error(message);
  error.code = 'invalid_request';
  return error;
}

function plainObject(value) {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value) &&
    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null));
}

function charLength(value) {
  return Array.from(value).length;
}

function isBoundedString(value, min, max) {
  return typeof value === 'string' && charLength(value) >= min && charLength(value) <= max;
}

function isPositiveSafeInteger(value) {
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 0;
}

function isNonNegativeSafeInteger(value) {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function isRfc3339(value) {
  if (typeof value !== 'string' || value.length > 64) return false;
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?(Z|[+-]\d{2}:\d{2})$/.test(value)) return false;
  return Number.isFinite(Date.parse(value));
}

function assertKeys(value, required, optional = []) {
  if (!plainObject(value)) throw bad('Invalid JSON body');
  const keys = Object.keys(value);
  for (const key of keys) {
    if (!required.includes(key) && !optional.includes(key)) throw bad(`Unknown body field: ${key}`);
  }
  for (const key of required) {
    if (!Object.hasOwn(value, key)) throw bad(`Missing body field: ${key}`);
  }
}

function assertIdArray(value, min, max) {
  if (!Array.isArray(value) || value.length < min || value.length > max) throw bad('Invalid member list');
  const seen = new Set();
  for (const item of value) {
    if (!isSnowflakeId(item)) throw bad('Invalid member identifier');
    if (seen.has(item)) throw bad('Duplicate member identifier');
    seen.add(item);
  }
}

const bodyValidators = {
  callAction(body) {
    assertKeys(body, ['command_id']);
    if (typeof body.command_id !== 'string' || !/^[0-9a-f]{32}$/.test(body.command_id)) throw bad('Invalid command ID');
  },
  callStart(body) {
    assertKeys(body, ['command_id', 'media_kind'], ['invite_user_ids']);
    if (!['audio', 'video'].includes(body.media_kind) || typeof body.command_id !== 'string' || !/^[0-9a-f]{32}$/.test(body.command_id)) throw bad('Invalid call');
    if (body.invite_user_ids !== undefined) assertIdArray(body.invite_user_ids, 1, 15);
  },
  callInvite(body) {
    assertKeys(body, ['command_id', 'invite_user_ids']);
    if (typeof body.command_id !== 'string' || !/^[0-9a-f]{32}$/.test(body.command_id)) throw bad('Invalid command ID');
    assertIdArray(body.invite_user_ids, 1, 15);
  },
  callRemove(body) {
    assertKeys(body, ['command_id', 'user_id']);
    if (typeof body.command_id !== 'string' || !/^[0-9a-f]{32}$/.test(body.command_id) || !isSnowflakeId(body.user_id)) throw bad('Invalid call member removal');
  },
  roomCreate(body) {
    assertKeys(body, ['type', 'member_ids'], ['name']);
    if (body.type === 'direct') {
      assertIdArray(body.member_ids, 1, 1);
      if (body.name !== undefined) throw bad('Direct rooms have no name');
      return;
    }
    if (body.type === 'group') {
      if (!isBoundedString(body.name, 1, 60)) throw bad('Invalid group name');
      assertIdArray(body.member_ids, 1, 499);
      return;
    }
    throw bad('Invalid room type');
  },
  memberAdd(body) {
    assertKeys(body, ['user_id']);
    if (!isSnowflakeId(body.user_id)) throw bad('Invalid member identifier');
  },
  memberMute(body) {
    assertKeys(body, ['expected_epoch', 'muted_until']);
    if (!isPositiveSafeInteger(body.expected_epoch)) throw bad('Invalid expected_epoch');
    if (body.muted_until !== null && !isRfc3339(body.muted_until)) throw bad('Invalid muted_until');
  },
  memberRole(body) {
    assertKeys(body, ['expected_epoch', 'role']);
    if (!isPositiveSafeInteger(body.expected_epoch)) throw bad('Invalid expected_epoch');
    if (body.role !== 'admin' && body.role !== 'member') throw bad('Invalid role');
  },
  roomProfile(body) {
    assertKeys(body, ['expected_profile_version'], ['name', 'announcement', 'avatar_file_id']);
    if (!isPositiveSafeInteger(body.expected_profile_version)) throw bad('Invalid expected_profile_version');
    if (body.name === undefined && body.announcement === undefined && body.avatar_file_id === undefined) {
      throw bad('No profile fields to update');
    }
    if (body.name !== undefined && !isBoundedString(body.name, 1, 60)) throw bad('Invalid group name');
    if (body.announcement !== undefined && !isBoundedString(body.announcement, 0, 500)) {
      throw bad('Invalid announcement');
    }
    if (body.avatar_file_id !== undefined && body.avatar_file_id !== null && !isSnowflakeId(body.avatar_file_id)) {
      throw bad('Invalid avatar_file_id');
    }
  },
  ownerTransfer(body) {
    assertKeys(body, ['target_user_id', 'expected_acl_version']);
    if (!isSnowflakeId(body.target_user_id)) throw bad('Invalid target user');
    if (!isPositiveSafeInteger(body.expected_acl_version)) throw bad('Invalid expected_acl_version');
  },
  muteAll(body) {
    assertKeys(body, ['mute_all', 'expected_acl_version']);
    if (typeof body.mute_all !== 'boolean') throw bad('Invalid mute_all');
    if (!isPositiveSafeInteger(body.expected_acl_version)) throw bad('Invalid expected_acl_version');
  },
  contactRequest(body) {
    assertKeys(body, ['target_id'], ['message']);
    if (!isSnowflakeId(body.target_id)) throw bad('Invalid target user');
    if (body.message !== undefined && !isBoundedString(body.message, 0, 200)) throw bad('Invalid message');
  },
  contactRemark(body) {
    assertKeys(body, ['remark']);
    if (!isBoundedString(body.remark, 0, 60)) throw bad('Invalid remark');
  },
  contactBatchRemark(body) {
    assertKeys(body, ['user_ids', 'remark']);
    assertIdArray(body.user_ids, 1, 100);
    if (!isBoundedString(body.remark, 0, 60)) throw bad('Invalid remark');
  },
  messageSend(body) {
    assertKeys(body, ['client_msg_id', 'content_type', 'content']);
    if (!isOpaqueId(body.client_msg_id)) throw bad('Invalid client_msg_id');
    if (body.content_type !== 'text/plain' && !isFileMessageContentType(body.content_type)) {
      throw bad('Unsupported content type');
    }
    if (typeof body.content !== 'string' || Buffer.byteLength(body.content, 'utf8') > MAX_MESSAGE_CONTENT_BYTES) throw bad('Invalid message content');
    if (isFileMessageContentType(body.content_type) && !parseFileMessageContent(body.content).ok) {
      throw bad('Invalid file message content');
    }
  },
  messagesBySeq(body) {
    assertKeys(body, ['room_id', 'seqs']);
    if (!isSnowflakeId(body.room_id) || !Array.isArray(body.seqs) || body.seqs.length < 1 || body.seqs.length > 20 ||
        !body.seqs.every(isPositiveSafeInteger) || new Set(body.seqs).size !== body.seqs.length) {
      throw bad('Invalid room or message sequences');
    }
  },
  read(body) {
    if (!plainObject(body) || typeof body.target !== 'string') throw bad('Invalid read target');
    if (body.target === 'all') {
      assertKeys(body, ['target']);
      return;
    }
    if (body.target === 'sequence') {
      assertKeys(body, ['target', 'last_read_seq']);
      if (!isNonNegativeSafeInteger(body.last_read_seq)) throw bad('Invalid last_read_seq');
      return;
    }
    if (body.target === 'messages') {
      assertKeys(body, ['target', 'message_ids']);
      if (!Array.isArray(body.message_ids) || body.message_ids.length < 1 || body.message_ids.length > 200) {
        throw bad('Invalid message_ids');
      }
      const seen = new Set();
      for (const id of body.message_ids) {
        if (!isSnowflakeId(id)) throw bad('Invalid message identifier');
        if (seen.has(id)) throw bad('Duplicate message identifier');
        seen.add(id);
      }
      return;
    }
    throw bad('Invalid read target');
  },
  conversationPin(body) {
    assertKeys(body, ['pinned']);
    if (typeof body.pinned !== 'boolean') throw bad('Invalid pinned');
  },
  stickerFavoriteAdd(body) {
    assertKeys(body, ['file_id'], ['source_message_id']);
    if (!isSnowflakeId(body.file_id)) throw bad('Invalid file_id');
    if (body.source_message_id !== undefined && !isSnowflakeId(body.source_message_id)) {
      throw bad('Invalid source_message_id');
    }
  },
  momentCreate(body) {
    assertKeys(body, ['client_moment_id', 'content', 'media', 'visibility'], ['target_user_ids']);
    if (!isOpaqueId(body.client_moment_id)) throw bad('Invalid client_moment_id');
    if (!isBoundedString(body.content, 0, 2000)) throw bad('Invalid moment content');
    if (!Array.isArray(body.media) || body.media.length > 9) throw bad('Invalid media list');
    let images = 0;
    let videos = 0;
    const seen = new Set();
    for (const item of body.media) {
      assertKeys(item, ['file_id', 'kind']);
      if (!isSnowflakeId(item.file_id)) throw bad('Invalid media file');
      if (!MOMENT_MEDIA_KINDS.has(item.kind)) throw bad('Invalid media kind');
      if (seen.has(item.file_id)) throw bad('Duplicate media file');
      seen.add(item.file_id);
      if (item.kind === 'image') images += 1; else videos += 1;
    }
    if (videos > 1 || (videos === 1 && images > 0)) throw bad('Invalid media shape');
    if (!MOMENT_VISIBILITIES.has(body.visibility)) throw bad('Invalid visibility');
    const targets = body.target_user_ids;
    if (body.visibility === 'selected' || body.visibility === 'excluded') {
      assertIdArray(targets, 1, 1000);
    } else if (targets !== undefined) {
      if (!Array.isArray(targets) || targets.length !== 0) throw bad('Unexpected audience');
    }
    if (body.content.length === 0 && body.media.length === 0) throw bad('Empty moment');
  },
  momentComment(body) {
    assertKeys(body, ['content'], ['reply_to_comment_id']);
    if (!isBoundedString(body.content, 1, 500)) throw bad('Invalid comment content');
    if (body.reply_to_comment_id !== undefined && !isSnowflakeId(body.reply_to_comment_id)) {
      throw bad('Invalid reply_to_comment_id');
    }
  },
  momentPrivacy(body) {
    assertKeys(body, ['hide_their_moments', 'hide_my_moments']);
    if (typeof body.hide_their_moments !== 'boolean' || typeof body.hide_my_moments !== 'boolean') {
      throw bad('Invalid privacy flags');
    }
  },
  momentCover(body) {
    assertKeys(body, ['file_id']);
    if (!isSnowflakeId(body.file_id)) throw bad('Invalid file_id');
  },
};

// Every route is an exact method + path template with an explicit query/body
// whitelist. No file/grant/internal routes belong here.
const routes = [
  { method: 'GET', service: 'collaboration', path: /^\/v1\/calls\/active$/, query: ['limit', 'cursor'], cursorFormat: 'rtc' },
  { method: 'GET', service: 'collaboration', path: new RegExp(`^/v1/calls/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'GET', service: 'collaboration', path: new RegExp(`^/v1/calls/${SNOWFLAKE_ID}/participants$`), query: [] },
  { method: 'POST', service: 'collaboration', path: new RegExp(`^/v1/calls/${SNOWFLAKE_ID}/(?:accept|decline|cancel|leave)$`), query: [], body: 'callAction' },
  { method: 'POST', service: 'collaboration', path: new RegExp(`^/v1/calls/${SNOWFLAKE_ID}/invite$`), query: [], body: 'callInvite' },
  { method: 'POST', service: 'collaboration', path: new RegExp(`^/v1/calls/${SNOWFLAKE_ID}/remove$`), query: [], body: 'callRemove' },
  { method: 'POST', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/calls$`), query: [], body: 'callStart' },
  { method: 'GET', service: 'identity', path: new RegExp(`^/v1/users/by-username/${USERNAME}$`), query: [] },
  { method: 'GET', service: 'identity', path: new RegExp(`^/v1/users/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'POST', service: 'collaboration', path: /^\/v1\/rooms$/, query: [], body: 'roomCreate' },
  { method: 'GET', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'GET', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/members$`), query: ['cursor', 'limit'] },
  { method: 'POST', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/members$`), query: [], body: 'memberAdd' },
  {
    method: 'DELETE',
    service: 'collaboration',
    path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/members/${SNOWFLAKE_ID}$`),
    query: ['expected_epoch'],
    requiredQuery: ['expected_epoch'],
  },
  { method: 'PATCH', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/members/${SNOWFLAKE_ID}$`), query: [], body: 'memberMute' },
  {
    method: 'PATCH',
    service: 'collaboration',
    path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/members/${SNOWFLAKE_ID}/role$`),
    query: [],
    body: 'memberRole',
  },
  { method: 'PATCH', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}$`), query: [], body: 'roomProfile' },
  {
    method: 'POST',
    service: 'collaboration',
    path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/owner-transfer$`),
    query: [],
    body: 'ownerTransfer',
  },
  { method: 'PUT', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/mute-all$`), query: [], body: 'muteAll' },
  {
    method: 'DELETE',
    service: 'collaboration',
    path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}$`),
    query: ['expected_acl_version'],
    requiredQuery: ['expected_acl_version'],
  },
  {
    method: 'GET',
    service: 'collaboration',
    path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/messages$`),
    query: ['before_seq', 'after_seq', 'after_change', 'limit'],
  },
  {
    method: 'POST',
    service: 'collaboration',
    path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/messages$`),
    query: [],
    body: 'messageSend',
    maxBodyBytes: MAX_MESSAGE_WIRE_BYTES,
  },
  {
    method: 'GET', service: 'collaboration', path: /^\/v1\/messages\/send-status$/,
    query: ['room_id', 'client_msg_id'], requiredQuery: ['room_id', 'client_msg_id'],
  },
  { method: 'POST', service: 'collaboration', path: /^\/v1\/messages\/by-seq$/, query: [], body: 'messagesBySeq' },
  { method: 'PUT', service: 'collaboration', path: new RegExp(`^/v1/conversations/${SNOWFLAKE_ID}/read$`), query: [], body: 'read' },
  { method: 'PATCH', service: 'collaboration', path: new RegExp(`^/v1/conversations/${SNOWFLAKE_ID}$`), query: [], body: 'conversationPin' },
  { method: 'POST', service: 'collaboration', path: new RegExp(`^/v1/rooms/${SNOWFLAKE_ID}/messages/${SNOWFLAKE_ID}/recall$`), query: [] },
  { method: 'POST', service: 'collaboration', path: /^\/v1\/contacts\/requests$/, query: [], body: 'contactRequest' },
  { method: 'PATCH', service: 'collaboration', path: /^\/v1\/contacts$/, query: [], body: 'contactBatchRemark' },
  {
    method: 'POST',
    service: 'collaboration',
    path: new RegExp(`^/v1/contacts/requests/${SNOWFLAKE_ID}/(?:accept|reject|cancel)$`),
    query: [],
  },
  { method: 'PATCH', service: 'collaboration', path: new RegExp(`^/v1/contacts/${SNOWFLAKE_ID}$`), query: [], body: 'contactRemark' },
  { method: 'DELETE', service: 'collaboration', path: new RegExp(`^/v1/contacts/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'POST', service: 'collaboration', path: /^\/v1\/stickers\/favorites$/, query: [], body: 'stickerFavoriteAdd' },
  { method: 'DELETE', service: 'collaboration', path: new RegExp(`^/v1/stickers/favorites/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'PUT', service: 'collaboration', path: new RegExp(`^/v1/contacts/blocks/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'DELETE', service: 'collaboration', path: new RegExp(`^/v1/contacts/blocks/${SNOWFLAKE_ID}$`), query: [] },
  { method: 'GET', service: 'realtime', path: /^\/v1\/sync$/, query: ['since', 'limit'] },
  { method: 'POST', service: 'social', path: /^\/v1\/moments$/, query: [], body: 'momentCreate' },
  {
    method: 'GET',
    service: 'social',
    path: /^\/v1\/moments\/feed$/,
    query: ['cursor', 'limit'],
    maxLimit: 50,
    cursorFormat: 'moments',
  },
  {
    method: 'GET',
    service: 'social',
    path: new RegExp(`^/v1/moments/users/${SNOWFLAKE_ID}$`),
    query: ['cursor', 'limit'],
    maxLimit: 50,
    cursorFormat: 'moments',
  },
  {
    method: 'GET',
    service: 'social',
    path: new RegExp(`^/v1/moments/privacy/${SNOWFLAKE_ID}$`),
    query: [],
  },
  {
    method: 'PUT',
    service: 'social',
    path: new RegExp(`^/v1/moments/privacy/${SNOWFLAKE_ID}$`),
    query: [],
    body: 'momentPrivacy',
  },
  { method: 'PUT', service: 'social', path: /^\/v1\/moments\/cover$/, query: [], body: 'momentCover' },
  { method: 'DELETE', service: 'social', path: /^\/v1\/moments\/cover$/, query: [] },
  {
    method: 'GET',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}$`),
    query: [],
  },
  {
    method: 'DELETE',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}$`),
    query: [],
  },
  {
    method: 'PUT',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/like$`),
    query: [],
  },
  {
    method: 'DELETE',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/like$`),
    query: [],
  },
  {
    method: 'GET',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/likes$`),
    query: ['cursor', 'limit'],
    maxLimit: 100,
    cursorFormat: 'moments',
  },
  {
    method: 'POST',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/comments$`),
    query: [],
    body: 'momentComment',
  },
  {
    method: 'GET',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/comments$`),
    query: ['cursor', 'limit'],
    maxLimit: 50,
    cursorFormat: 'moments',
  },
  {
    method: 'GET',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/comments/${SNOWFLAKE_ID}/replies$`),
    query: ['cursor', 'limit'],
    maxLimit: 100,
    cursorFormat: 'moments',
  },
  {
    method: 'DELETE',
    service: 'social',
    path: new RegExp(`^/v1/moments/${SNOWFLAKE_ID}/comments/${SNOWFLAKE_ID}$`),
    query: [],
  },
];

function queryValue(key, value, route) {
  if (typeof value !== 'string' || value.length === 0 || value.length > MAX_QUERY_VALUE) {
    throw bad(`Invalid query value for ${key}`);
  }
  if (key === 'room_id' && isSnowflakeId(value)) return value;
  if (key === 'client_msg_id' && isOpaqueId(value)) return value;
  if (NUMERIC_QUERY.has(key)) {
    if (!/^[0-9]+$/.test(value)) throw bad(`Invalid numeric query value for ${key}`);
    const parsed = BigInt(value);
    if (parsed <= 0n || parsed > INT64_MAX) throw bad(`Invalid numeric query value for ${key}`);
    if (key === 'limit' && (parsed < 1n || parsed > BigInt(route?.maxLimit ?? 100))) throw bad('Invalid limit');
    return value;
  }
  if (OPAQUE_QUERY.has(key)) {
    if (/[\u0000-\u001f\u007f]/.test(value)) throw bad(`Invalid query value for ${key}`);
    if (key === 'cursor' && route?.cursorFormat === 'moments' && !MOMENT_CURSOR.test(value)) {
      throw bad('Invalid cursor');
    }
    if (key === 'cursor' && route?.cursorFormat === 'rtc' && !isCallCursor(value)) throw bad('Invalid cursor');
    return value;
  }
  throw bad(`Query ${key} is not allowed`);
}

export function validateChatRequest(input) {
  if (!plainObject(input)) throw bad();
  for (const key of Object.keys(input)) {
    if (!['method', 'path', 'query', 'body'].includes(key)) throw bad();
  }
  const { method, path, query, body } = input;
  if (typeof method !== 'string' || typeof path !== 'string') throw bad();
  if (path.length === 0 || path.length > 2048 || path.includes('?') || path.includes('#') ||
      path.includes('\\') || path.includes('%') || path.includes('//')) {
    throw bad('Invalid API path');
  }
  const matches = routes.filter(route => route.method === method && route.path.test(path));
  if (matches.length !== 1) throw bad('API route is not allowed');
  const route = matches[0];
  for (const id of path.match(route.path)?.slice(1) ?? []) {
    if (!isSnowflakeId(id)) throw bad('Invalid API identifier');
  }

  if (query !== undefined && !plainObject(query)) throw bad('Invalid query');
  const normalizedQuery = {};
  for (const [key, value] of Object.entries(query ?? {})) {
    if (!route.query.includes(key)) throw bad(`Query ${key} is not allowed`);
    normalizedQuery[key] = queryValue(key, value, route);
  }
  for (const key of route.requiredQuery ?? []) {
    if (!Object.hasOwn(normalizedQuery, key)) throw bad(`Missing query ${key}`);
  }
  if (route.query.includes('before_seq') || route.query.includes('after_change')) {
    const modes = ['before_seq', 'after_seq', 'after_change'].filter(key => Object.hasOwn(normalizedQuery, key));
    if (modes.length > 1) throw bad('Conflicting message query modes');
  }

  if (route.body) {
    const validate = bodyValidators[route.body];
    if (!validate) throw bad('API route is not allowed');
    if (body === undefined) throw bad('Invalid JSON body');
    validate(body);
    let bytes;
    try {
      bytes = Buffer.byteLength(JSON.stringify(body), 'utf8');
    } catch {
      throw bad('Invalid JSON body');
    }
    if (bytes > (route.maxBodyBytes ?? CHAT_MAX_REQUEST_BYTES)) throw bad('Request body too large');
  } else if (body !== undefined) {
    throw bad('Request body is not allowed');
  }

  const queryString = new URLSearchParams(normalizedQuery).toString();
  return { service: route.service, method, path, queryString, body };
}

export function chatError(status, text) {
  try {
    const parsed = JSON.parse(text);
    const error = parsed?.error;
    if (error && typeof error.code === 'string' && typeof error.message === 'string') {
      return {
        code: error.code,
        message: error.message,
        ...(typeof error.request_id === 'string' ? { request_id: error.request_id } : {}),
        ...(typeof error.reset_scope === 'string' ? { reset_scope: error.reset_scope } : {}),
        ...(typeof error.retryable === 'boolean' ? { retryable: error.retryable } : {}),
        status,
      };
    }
  } catch {
    // Controlled fallback below; never surface raw server text.
  }
  return {
    code: status >= 500 ? 'dependency_unavailable' : 'http_error',
    message: status >= 500 ? '服务暂时不可用。' : '服务返回了非预期响应。',
    status,
  };
}

export function chatTransportError(reason) {
  const messages = {
    timeout: '请求超时。',
    cancelled: '请求已取消。',
    response_too_large: '服务响应过大。',
    network_error: '无法连接服务。',
  };
  return {
    code: reason === 'response_too_large' ? 'invalid_response' : reason,
    message: messages[reason] ?? '无法连接服务。',
    status: 0,
  };
}

export async function sendChatRequest(endpoints, target, token, signal) {
  const endpoint = endpoints[target.service];
  if (typeof endpoint !== 'string') {
    return { ok: false, error: { code: 'invalid_request', message: 'Invalid service endpoint', status: 0 } };
  }
  const suffix = target.queryString ? `?${target.queryString}` : '';
  const response = await boundedJsonRequest(
    endpoint,
    target.method,
    `${target.path}${suffix}`,
    token,
    target.body,
    signal,
    { deadlineMs: CHAT_DEADLINE_MS, maxResponseBytes: CHAT_MAX_RESPONSE_BYTES },
  );
  if (response.error) return { ok: false, error: chatTransportError(response.error) };
  if (response.status >= 200 && response.status < 300) {
    if (response.status === 204) return { ok: true, status: response.status, data: null };
    if (response.text.length === 0) return { ok: true, status: response.status, data: null };
    try {
      return { ok: true, status: response.status, data: JSON.parse(response.text) };
    } catch {
      return { ok: false, error: { code: 'invalid_response', message: '服务返回了非预期响应。', status: response.status } };
    }
  }
  return { ok: false, error: chatError(response.status, response.text) };
}

export async function chatRequest(endpoints, input, token, signal) {
  const target = validateChatRequest(input);
  return sendChatRequest(endpoints, target, token, signal);
}
