import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CONNECT_TIMEOUT_MS,
  MAX_RECONNECT_ATTEMPTS,
  RECONNECT_BASES,
  connectionClosed,
  connectionOpened,
  initialConnection,
  manualReconnect,
  reconnectDelay,
  stopConnection,
} from '../src/features/chat/model/connection.ts';

test('reconnect backoff is jittered within 20 percent and capped at 30 seconds', () => {
  assert.equal(CONNECT_TIMEOUT_MS, 10000);
  assert.equal(MAX_RECONNECT_ATTEMPTS, 6);
  for (let index = 0; index < RECONNECT_BASES.length; index += 1) {
    const base = RECONNECT_BASES[index];
    assert.equal(reconnectDelay(index, 0.5), base);
    assert.ok(reconnectDelay(index, 0) >= Math.floor(base * 0.8));
    assert.ok(reconnectDelay(index, 1) <= Math.ceil(base * 1.2));
  }
  assert.equal(reconnectDelay(99, 0.5), 30000);
});

test('six automatic retries end in offline and manual reconnect resets the attempt', () => {
  let state = initialConnection(1);
  for (let round = 0; round < 7; round += 1) {
    state = connectionClosed(state, 1, 1006, 0.5);
    if (round < 6) {
      assert.equal(state.status, 'reconnecting');
      assert.equal(state.attempt, round + 1);
    }
  }
  assert.equal(state.status, 'offline');
  assert.equal(state.attempt, 6);
  const manual = manualReconnect(state, 1);
  assert.equal(manual.status, 'connecting');
  assert.equal(manual.attempt, 0);
  assert.equal(manual.waitMs, null);
  const opened = connectionOpened(manual, 1);
  assert.equal(opened.status, 'open');
});

test('terminal auth/protocol closures do not auto or manually reconnect', () => {
  for (const code of [4401, 1008]) {
    const terminal = connectionClosed(initialConnection(3), 3, code);
    assert.equal(terminal.status, 'terminal');
    assert.equal(terminal.terminalCode, code);
    assert.equal(manualReconnect(terminal, 3).status, 'terminal');
  }
});

test('stale generations cannot modify connection state', () => {
  const state = connectionOpened(initialConnection(2), 2);
  assert.equal(connectionClosed(state, 1, 1006).status, 'open');
  assert.equal(connectionOpened(state, 1).status, 'open');
  assert.equal(manualReconnect(state, 1).status, 'open');
  assert.equal(stopConnection(state, 1), state);
  assert.equal(stopConnection(state, 2).generation, 3);
});
