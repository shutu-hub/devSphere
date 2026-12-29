import assert from 'node:assert/strict';
import { test } from 'node:test';
import { analyzePairedMetric } from './paired-rtc-statistics.mjs';

function schedule(metric, a, b) {
  const plan = Array.from({ length: 10 }, (_, index) => ({
    id: String(index + 1),
    order: index % 2 ? 'BA' : 'AB',
  }));
  const observations = plan.map(pair => ({
    ...pair,
    a: { status: 'passed', value: a, evidence: `${pair.id}/go` },
    b: { status: 'passed', value: b, evidence: `${pair.id}/rust` },
  }));
  return { metric, plan, observations };
}

test('uses the direction of the metric and accepts the exact frozen lower bound', () => {
  for (const input of [schedule('cpu', 100, 80), schedule('capacity', 100, 120)]) {
    const result = analyzePairedMetric(input);
    assert.equal(result.status, 'passed');
    assert.ok(Math.abs(result.interval95.lower - 0.20) < 1e-12);
    assert.equal(result.plannedPairs, 10);
  }
});

test('keeps failed arms, missing pairs and a zero baseline in the scheduled denominator', () => {
  const input = schedule('weakInterruption', 100, 20);
  input.observations.pop();
  input.observations[0].b.status = 'failed';
  input.observations[1].a.value = 0;
  const result = analyzePairedMetric(input);
  assert.equal(result.status, 'failed');
  assert.equal(result.plannedPairs, 10);
  assert.equal(result.failedPairs, 1);
  assert.equal(result.blockedPairs, 2);
  assert.equal(result.interval95, null);
  assert.equal(result.rows.at(-1).a.reason, 'missing observation');
});

test('rejects repeated pair IDs and incorrect execution order', () => {
  const input = schedule('steadyMemory', 100, 80);
  assert.throws(() => analyzePairedMetric({
    ...input, observations: [...input.observations, input.observations[0]],
  }), /duplicate pair/);
  input.observations[1].order = 'AB';
  assert.throws(() => analyzePairedMetric(input), /reordered/);
});

test('reuses the seeded paired distribution and fails an uncertain improvement', () => {
  const input = schedule('failoverP95', 100, 60);
  input.observations[0].b.value = 190;
  const result = analyzePairedMetric(input);
  assert.deepEqual(analyzePairedMetric(input), result);
  assert.ok(result.estimate > 0.20);
  assert.ok(result.interval95.lower < 0.20);
  assert.equal(result.status, 'failed');
});
