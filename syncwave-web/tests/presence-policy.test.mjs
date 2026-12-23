import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildPresenceSubscriptionFrame,
  MAX_PRESENCE_TARGETS,
  validatePresenceSubscriptionsInput,
} from '../electron/presence-policy.mjs';

const targetA = '9007199254740993001';
const targetB = '9007199254740993002';

function valid(extra = {}) {
  return {
    request_id: 'presence-1',
    subscribe_user_ids: [targetA],
    unsubscribe_user_ids: [targetB],
    ...extra,
  };
}

test('presence subscriptions accept exact id arrays and build the fixed v5 frame', () => {
  const input = validatePresenceSubscriptionsInput(valid());
  assert.deepEqual(input, valid());
  assert.deepEqual(validatePresenceSubscriptionsInput({ request_id: 'read-only' }), {
    request_id: 'read-only', subscribe_user_ids: [], unsubscribe_user_ids: [],
  });
  assert.deepEqual(JSON.parse(buildPresenceSubscriptionFrame(valid())), {
    type: 'presence.subscriptions', version: 5, request_id: 'presence-1',
    subscribe_user_ids: [targetA], unsubscribe_user_ids: [targetB],
  });
});

test('presence subscriptions reject malformed, duplicate, overlapping, and oversized input', () => {
  for (const invalid of [
    null, [], 'presence', {}, valid({ request_id: '' }), valid({ request_id: 'x'.repeat(65) }),
    valid({ request_id: 1 }), valid({ extra: true }), valid({ subscribe_user_ids: targetA }),
    valid({ subscribe_user_ids: [targetA, targetA] }),
    valid({ unsubscribe_user_ids: [targetB, targetB] }),
    valid({ subscribe_user_ids: [targetA], unsubscribe_user_ids: [targetA] }),
    valid({ subscribe_user_ids: ['01'] }), valid({ subscribe_user_ids: ['01a27d62-7daf-7c73-ab5f-6c8e4709ac11'] }),
    valid({ subscribe_user_ids: [123] }),
    valid({ subscribe_user_ids: Array.from({ length: MAX_PRESENCE_TARGETS + 1 }, (_, index) =>
      String(9007199254741000000n + BigInt(index))) }),
  ]) {
    assert.throws(() => validatePresenceSubscriptionsInput(invalid));
  }
});
