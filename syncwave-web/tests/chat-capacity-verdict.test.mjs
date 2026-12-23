import assert from 'node:assert/strict';
import test from 'node:test';
import { passesCapacityPhase } from './chat-capacity-verdict.mjs';

function delivered(phase, attempted, targets) {
  return {
    phase, attempted, accepted: attempted, persisted: attempted, fullyDelivered: attempted,
    recipientsExpected: attempted * targets, recipientsObserved: attempted * targets,
  };
}

test('a complete mixed soak requires actual history, read and media activity inside its window', () => {
  const files = delivered('S-media', 20, 500);
  const auxiliary = { inWindow: { GET: 120, PUT: 120, media: 20 }, failures: 0, agentIncluded: true };
  const phase = {
    ...delivered('S-hot', 30000, 500),
    windowMs: 600000,
    targetTextPerSecond: 50,
    skippedSlots: 0,
    files,
    auxiliary,
  };
  assert.equal(passesCapacityPhase(phase), true);
  assert.equal(passesCapacityPhase({ ...phase, files: delivered('S-media', 0, 500) }), false);
  for (const operation of ['GET', 'PUT', 'media']) {
    const missing = { ...auxiliary, inWindow: { ...auxiliary.inWindow, [operation]: 0 } };
    assert.equal(passesCapacityPhase({ ...phase, auxiliary: missing }), false, operation);
  }
  assert.equal(passesCapacityPhase({ ...phase, auxiliary: { ...auxiliary, agentIncluded: false } }), false);
});

test('a hot-room burst with a reduced recipient denominator fails even if every listed target received it', () => {
  const timing = { acceptMs: { p99: 30 }, durableObservedMs: { p99: 200 }, onlineTailMs: { p99: 200 } };
  assert.equal(passesCapacityPhase({ ...delivered('B10', 1000, 500), ...timing }), true);
  assert.equal(passesCapacityPhase({ ...delivered('B10', 1000, 499), ...timing }), false);
  assert.equal(passesCapacityPhase({ ...delivered('A10', 1000, 2), ...timing }), true);
});
