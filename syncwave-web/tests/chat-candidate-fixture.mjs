import assert from 'node:assert/strict';
import path from 'node:path';
import { createGroup, services } from './chat-helpers.mjs';

export const usesPackedCandidate = process.env.SYNCWAVE_TEST_PACKAGED_PACKED_CANDIDATE === '1';

export function isCandidateRoom(room) {
  if (!usesPackedCandidate) return true;
  assert.equal(services.collaboration, 'http://127.0.0.1:39296');
  assert.equal(services.realtime, 'http://127.0.0.1:39297');
  assert.equal(services.realtimeB, 'http://127.0.0.1:39298');
  assert.match(room.id, /^[1-9][0-9]{0,18}$/);
  let hash = 14695981039346656037n;
  for (const byte of Buffer.from(room.id)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 1099511628211n);
  return hash % 32n >= 16n;
}

export async function createFixtureGroup(token, name, members) {
  if (!usesPackedCandidate) return createGroup(token, name, members);
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const room = await createGroup(token, `${name} ${attempt}`, members);
    if (isCandidateRoom(room)) return room;
  }
  assert.fail('packaged fixture needs a room owned by the isolated candidate');
}

export function fixtureScreenshotPath(name, candidateName = name) {
  if (!usesPackedCandidate) return path.join('test-results', name);
  const directory = process.env.SYNCWAVE_TEST_PACKAGED_EVIDENCE;
  assert.ok(directory && path.isAbsolute(directory));
  return path.join(directory, candidateName);
}
