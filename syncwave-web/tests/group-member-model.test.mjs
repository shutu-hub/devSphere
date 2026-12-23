import test from 'node:test';
import assert from 'node:assert/strict';
import {
  canRemoveGroupMember, groupMemberActionIds,
} from '../src/features/groups/group-member-model.ts';

test('group member actions follow viewer role, target role, and self rules', () => {
  assert.deepEqual(groupMemberActionIds('owner', false, 'admin', true), ['mute', 'role', 'transfer', 'remove']);
  assert.deepEqual(groupMemberActionIds('owner', false, 'member', true), ['mute', 'role', 'transfer', 'remove']);
  assert.deepEqual(groupMemberActionIds('owner', false, 'owner', true), []);
  assert.deepEqual(groupMemberActionIds('owner', true, 'owner', true), []);
  assert.deepEqual(groupMemberActionIds('admin', false, 'member', true), ['mute', 'remove']);
  assert.deepEqual(groupMemberActionIds('admin', false, 'admin', true), []);
  assert.deepEqual(groupMemberActionIds('admin', false, 'owner', true), []);
  assert.deepEqual(groupMemberActionIds('admin', true, 'admin', true), ['exit']);
  assert.deepEqual(groupMemberActionIds('member', false, 'admin', true), []);
  assert.deepEqual(groupMemberActionIds('member', false, 'member', true), []);
  assert.deepEqual(groupMemberActionIds('member', true, 'member', true), ['exit']);
});

test('group removal permission is inactive/group aware and never removes an owner', () => {
  assert.equal(canRemoveGroupMember('owner', false, 'admin', true), true);
  assert.equal(canRemoveGroupMember('owner', false, 'owner', true), false);
  assert.equal(canRemoveGroupMember('admin', false, 'member', true), true);
  assert.equal(canRemoveGroupMember('admin', false, 'admin', true), false);
  assert.equal(canRemoveGroupMember('member', false, 'member', true), false);
  assert.equal(canRemoveGroupMember('owner', false, 'member', false), false);
});
