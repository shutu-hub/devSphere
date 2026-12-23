import test from 'node:test';
import assert from 'node:assert/strict';
import { compareSnowflakeIds, isSnowflakeId, isOpaqueId } from '../src/shared/lib/snowflake-id.ts';
import { createClientMsgId } from '../src/shared/lib/random-id.ts';
import { isAuthUser } from '../electron/auth-policy.mjs';

const legacyUuid = '01a27d62-7daf-7c73-ab5f-6c8e4709ac11';

test('Snowflake IDs are strict positive signed-63-bit decimal strings', () => {
  for (const value of ['1', '42', '9007199254740993', '9007199254740993001', '9223372036854775807']) {
    assert.equal(isSnowflakeId(value), true, value);
  }
  for (const value of [
    '', ' ', ' 1', '1 ', '0', '00', '01', '0123', '-1', '+1', '1.0', '1e3', '0x1', 'abc',
    legacyUuid, '9223372036854775808', '9999999999999999999', '12345678901234567890',
    1, 9007199254740993, null, undefined, {}, ['1'],
  ]) {
    assert.equal(isSnowflakeId(value), false, String(value));
  }
  const max = '9223372036854775807';
  assert.equal(isSnowflakeId(max), true);
  assert.equal(isSnowflakeId(String(BigInt(max) + 1n)), false);
});

test('opaque protocol IDs keep the previous bounded whitelist instead of Snowflake rules', () => {
  for (const value of ['client-1', 'request:retry.2', 'a'.repeat(64), legacyUuid]) {
    assert.equal(isOpaqueId(value), true, value);
  }
  for (const value of ['', 'a'.repeat(65), 'bad id', 'bad/id', '\u0000', 1, null]) {
    assert.equal(isOpaqueId(value), false, String(value));
  }
  assert.equal(isOpaqueId('client-1'), true);
  assert.equal(isSnowflakeId('client-1'), false);
});

test('Snowflake tie-break comparison is numeric and never uses Number', () => {
  assert.equal(compareSnowflakeIds('9007199254740993', '9007199254740993001'), -1);
  assert.equal(compareSnowflakeIds('9007199254740993001', '9007199254740993'), 1);
  assert.equal(compareSnowflakeIds('9007199254740993001', '9007199254740993001'), 0);
});

test('client_msg_id is CSPRNG hex within the existing whitelist and never a UUID', () => {
  const seen = new Set();
  for (let index = 0; index < 128; index += 1) {
    const id = createClientMsgId();
    assert.match(id, /^[0-9a-f]{32}$/);
    assert.equal(isOpaqueId(id), true);
    assert.equal(id.includes('-'), false);
    seen.add(id);
  }
  assert.equal(seen.size, 128);
});

test('auth user responses require a Snowflake id and reject legacy UUID ids', () => {
  const base = {
    username: 'alice', display_name: 'Alice', bio: '', avatar_url: null,
    created_at: '2026-12-16T00:00:00Z', updated_at: '2026-12-16T00:00:00Z',
  };
  assert.equal(isAuthUser({ ...base, id: '9223372036854775807' }), true);
  assert.equal(isAuthUser({ ...base, id: '9007199254740993001' }), true);
  for (const id of [legacyUuid, '0', '01', '-1', '9223372036854775808', '', 1]) {
    assert.equal(isAuthUser({ ...base, id }), false, String(id));
  }
});
