import test from 'node:test';
import assert from 'node:assert/strict';
import {
  contactName,
  incomingRequestCount,
  relationInfo,
  remarkFor,
  sortedBlocks,
  sortedContacts,
  sortedRequests,
} from '../src/features/contacts/model.ts';

const self = '9007199254740993001';
const peer = '9007199254740993002';
const third = '9007199254740993003';
const earlier = '2026-12-16T00:00:00Z';
const later = '2026-12-16T00:00:05Z';

const contacts = [
  { user_id: peer, remark: '老友', created_at: earlier },
  { user_id: third, remark: null, created_at: later },
];
const none = [];

test('contacts/requests/blocks use stable created_at DESC then ID DESC ordering', () => {
  assert.deepEqual(sortedContacts(contacts).map(item => item.user_id), [third, peer]);
  const same = [
    { user_id: third, remark: null, created_at: earlier },
    { user_id: peer, remark: null, created_at: earlier },
  ];
  assert.deepEqual(sortedContacts(same).map(item => item.user_id), [third, peer]);
  const requests = [
    { id: peer, requester_id: third, target_id: self, message: '', status: 'pending', created_at: earlier },
    { id: third, requester_id: self, target_id: peer, message: '', status: 'pending', created_at: later },
  ];
  assert.deepEqual(sortedRequests(requests).map(item => item.id), [third, peer]);
  const blocks = [
    { user_id: peer, created_at: earlier },
    { user_id: third, created_at: earlier },
  ];
  assert.deepEqual(sortedBlocks(blocks).map(item => item.user_id), [third, peer]);
});

test('display names prefer the private remark, never fall back to a user ID', () => {
  const profile = {
    id: peer, username: 'bob', display_name: 'Bob', bio: '', avatar_url: null,
    created_at: earlier, updated_at: earlier,
  };
  assert.equal(contactName(profile, '老友', 'ready'), '老友');
  assert.equal(contactName(profile, null, 'ready'), 'Bob');
  assert.equal(contactName({ ...profile, display_name: '' }, null, 'ready'), 'bob');
  assert.equal(contactName(null, '老友', 'loading'), '老友');
  assert.equal(contactName(null, null, 'loading'), '加载中…');
  assert.equal(contactName(null, null, 'error'), '资料暂不可用');
  assert.equal(contactName(null, null, 'error').includes(peer), false);
  assert.equal(contactName(null, null, 'loading').includes(peer), false);
});

test('relation facts require complete collections and respect block precedence', () => {
  assert.equal(relationInfo(self, peer, undefined, none, none), null, 'partial collections are not authoritative');
  assert.equal(relationInfo(self, peer, contacts, none, none).kind, 'friend');
  assert.equal(relationInfo(self, peer, contacts, none, none).remark, '老友');
  assert.equal(remarkFor(contacts, peer), '老友');
  assert.equal(relationInfo(self, peer, none, none, none).kind, 'none');
  assert.equal(relationInfo(self, peer, contacts, none, [{ user_id: peer, created_at: earlier }]).kind, 'blocked',
    'block wins over a stale friendship view');
  const incoming = [{
    id: third, requester_id: peer, target_id: self, message: '', status: 'pending', created_at: earlier,
  }];
  const relation = relationInfo(self, peer, none, incoming, none);
  assert.equal(relation.kind, 'incoming');
  assert.equal(relation.requestId, third);
  const outgoing = [{
    id: peer, requester_id: self, target_id: peer, message: '', status: 'pending', created_at: earlier,
  }];
  assert.equal(relationInfo(self, peer, none, outgoing, none).kind, 'outgoing');
  assert.equal(relationInfo(self, third, none, outgoing, none).kind, 'none',
    'requests for a different target do not affect this user');
  assert.equal(incomingRequestCount(incoming, self), 1);
  assert.equal(incomingRequestCount(outgoing, self), 0);
  assert.equal(incomingRequestCount(undefined, self), 0);
});
