import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const fixtureDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(fixtureDir, '../../..');
const vectors = JSON.parse(fs.readFileSync(path.join(fixtureDir, 'ws_v5_contract.json'), 'utf8'));
const specs = [
  'openim-identity',
  'openim-relationships',
  'openim-groups',
  'openim-conversations',
  'openim-messages',
  'openim-notifications',
  'openim-object-files',
  'openim-client',
];

function requirementHeadings(spec) {
  const file = path.join(repoRoot, 'openspec/changes/openim-im-parity/specs', spec, 'spec.md');
  const text = fs.readFileSync(file, 'utf8');
  return [...text.matchAll(/^### Requirement: (.+)$/gm)].map(match => match[1].trim());
}

test('v5 contract capability matrix covers every OpenSpec requirement exactly once', () => {
  const expected = new Set();
  for (const spec of specs) {
    const headings = requirementHeadings(spec);
    assert.ok(headings.length > 0, `${spec} must contain requirements`);
    for (const heading of headings) expected.add(`${spec}|${heading}`);
  }

  const actual = new Set();
  for (const entry of vectors.capability_matrix) {
    const key = `${entry.spec}|${entry.requirement}`;
    assert.ok(expected.has(key), `matrix entry not present in capability specs: ${key}`);
    assert.ok(!actual.has(key), `duplicate matrix entry: ${key}`);
    actual.add(key);
  }
  assert.deepEqual([...actual].sort(), [...expected].sort());
});

test('v5 contract matrix coverage and vector references are complete', () => {
  const ids = new Set();
  for (const section of ['subprotocol_cases', 'frames']) {
    for (const entry of vectors[section]) {
      assert.ok(!ids.has(entry.id), `duplicate vector id ${entry.id}`);
      ids.add(entry.id);
    }
  }

  const allowed = new Set(['ws', 'sync', 'http', 'service', 'ui']);
  for (const entry of vectors.capability_matrix) {
    assert.ok(Array.isArray(entry.coverage) && entry.coverage.length > 0);
    for (const value of entry.coverage) assert.ok(allowed.has(value), `${entry.spec}:${entry.requirement} coverage ${value}`);
    assert.ok(Array.isArray(entry.vectors));
    for (const vectorId of entry.vectors) {
      assert.ok(ids.has(vectorId), `${entry.spec}:${entry.requirement} references unknown vector ${vectorId}`);
    }
    if (entry.coverage.includes('ws')) {
      assert.ok(entry.vectors.length > 0, `${entry.spec}:${entry.requirement} has ws coverage but no vector`);
    }
  }
});

test('v5 contract vector frame types and handshake rejection are represented', () => {
  const declared = new Set(vectors.frame_types.map(entry => `${entry.direction}|${entry.type}`));
  const observed = new Set();
  for (const entry of vectors.frames) {
    assert.equal(entry.expected, 'accept');
    assert.equal(entry.frame.version, 5);
    const key = `${entry.direction}|${entry.frame.type}`;
    assert.ok(declared.has(key), `undeclared frame type ${key} in ${entry.id}`);
    observed.add(key);
  }
  assert.deepEqual([...observed].sort(), [...declared].sort(), 'each declared frame type needs a v5 example');

  assert.ok(vectors.subprotocol_cases.some(entry => entry.id === 'H-V5-EXACT' && entry.expected === 'accept'));
  assert.ok(vectors.subprotocol_cases.some(entry => entry.expected === 'reject'));
});
