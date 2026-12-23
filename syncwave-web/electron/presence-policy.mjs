import { isOpaqueId, isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';
import { PROTOCOL_VERSION } from '../src/shared/realtime/protocol.ts';

export const MAX_PRESENCE_TARGETS = 1000;

function plainObject(value) {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value) &&
    (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null));
}

function idArray(value, field) {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.length > MAX_PRESENCE_TARGETS) {
    throw new Error(`Invalid presence ${field}`);
  }
  const seen = new Set();
  for (const id of value) {
    if (!isSnowflakeId(id)) throw new Error(`Invalid presence ${field}`);
    if (seen.has(id)) throw new Error(`Duplicate presence ${field}`);
    seen.add(id);
  }
  return [...value];
}

export function validatePresenceSubscriptionsInput(value) {
  if (!plainObject(value)) throw new Error('Invalid presence subscription request');
  for (const key of Object.keys(value)) {
    if (!['request_id', 'subscribe_user_ids', 'unsubscribe_user_ids'].includes(key)) {
      throw new Error('Unknown presence subscription field');
    }
  }
  if (!isOpaqueId(value.request_id)) throw new Error('Invalid presence request ID');
  const subscribe = idArray(value.subscribe_user_ids, 'subscribe_user_ids');
  const unsubscribe = idArray(value.unsubscribe_user_ids, 'unsubscribe_user_ids');
  const subscribeSet = new Set(subscribe);
  if (unsubscribe.some(id => subscribeSet.has(id))) {
    throw new Error('Presence subscribe and unsubscribe targets overlap');
  }
  return {
    request_id: value.request_id,
    subscribe_user_ids: subscribe,
    unsubscribe_user_ids: unsubscribe,
  };
}

export function buildPresenceSubscriptionFrame(input) {
  const normalized = validatePresenceSubscriptionsInput(input);
  return JSON.stringify({
    type: 'presence.subscriptions',
    version: PROTOCOL_VERSION,
    request_id: normalized.request_id,
    subscribe_user_ids: normalized.subscribe_user_ids,
    unsubscribe_user_ids: normalized.unsubscribe_user_ids,
  });
}
