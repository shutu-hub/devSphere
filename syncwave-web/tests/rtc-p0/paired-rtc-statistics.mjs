import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const thresholds = new Map([
  ['cpu', 0.20],
  ['steadyMemory', 0.15],
  ['capacity', 0.20],
  ['weakInterruption', 0.20],
  ['failoverP95', 0.20],
]);
const repetitions = 20000;
const seed = 0x91d3ec3d;

function pairedInterval(gains) {
  let state = seed;
  const samples = new Array(repetitions);
  for (let replicate = 0; replicate < repetitions; replicate++) {
    let sum = 0;
    for (let draw = 0; draw < gains.length; draw++) {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      const index = Math.floor((state >>> 0) / 0x1_0000_0000 * gains.length);
      sum += gains[index] / gains.length;
    }
    samples[replicate] = sum;
  }
  samples.sort((left, right) => left - right);
  const quantile = fraction => samples[Math.ceil(fraction * repetitions) - 1];
  return { lower: quantile(0.025), upper: quantile(0.975), repetitions, seed };
}

export function analyzePairedMetric({ metric, plan, observations }) {
  assert.ok(thresholds.has(metric), 'unknown paired RTC metric');
  assert.ok(Array.isArray(plan) && Array.isArray(observations), 'paired plan and observations are required');
  const orders = new Map();
  let previousOrder;
  for (const { id, order } of plan) {
    assert.ok(typeof id === 'string' && id.length && !orders.has(id), 'duplicate or invalid planned pair ID');
    assert.ok((order === 'AB' || order === 'BA') && order !== previousOrder, 'pair orders must alternate');
    orders.set(id, order);
    previousOrder = order;
  }
  const measured = new Map();
  for (const observation of observations) {
    const { id, order } = observation;
    assert.ok(orders.has(id) && orders.get(id) === order && !measured.has(id), 'unexpected, reordered, or duplicate pair');
    measured.set(id, observation);
  }

  const rows = plan.map(({ id, order }) => {
    const measurement = measured.get(id);
    const arms = {};
    for (const name of ['a', 'b']) {
      const arm = measurement?.[name];
      if (arm === undefined) {
        arms[name] = { status: 'blocked', reason: 'missing observation' };
        continue;
      }
      assert.ok(['passed', 'blocked', 'failed'].includes(arm.status), 'invalid arm result');
      assert.ok(typeof arm.evidence === 'string' && arm.evidence.trim(), 'arm evidence is required');
      assert.ok(arm.status !== 'passed' || (Number.isFinite(arm.value) && arm.value >= 0), 'invalid measured value');
      arms[name] = arm;
    }
    const { a, b } = arms;
    const status = [a, b].some(arm => arm.status === 'failed') ? 'failed'
      : [a, b].some(arm => arm.status === 'blocked') || a.value === 0 ? 'blocked' : 'passed';
    const gain = status === 'passed' ? (metric === 'capacity' ? b.value - a.value : a.value - b.value) / a.value : null;
    if (gain !== null) assert.ok(Number.isFinite(gain), 'paired gain overflow');
    return { id, order, status, gain, ...arms };
  });
  const threshold = thresholds.get(metric);
  const failures = rows.filter(row => row.status === 'failed').length;
  const blocked = rows.filter(row => row.status === 'blocked').length;
  const base = { metric, threshold, plannedPairs: rows.length, failedPairs: failures, blockedPairs: blocked, rows };
  if (failures || blocked || rows.length < 10) {
    return { ...base, status: failures ? 'failed' : 'blocked', estimate: null, interval95: null };
  }
  const gains = rows.map(row => row.gain);
  const estimate = gains.reduce((sum, gain) => sum + gain / gains.length, 0);
  const interval95 = pairedInterval(gains);
  const meetsThreshold = interval95.lower + 8 * Number.EPSILON >= threshold;
  return { ...base, status: meetsThreshold ? 'passed' : 'failed', estimate, interval95 };
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  if (process.argv.length !== 3) throw new Error('Usage: node paired-rtc-statistics.mjs <metric-evidence.json>');
  const result = analyzePairedMetric(JSON.parse(await readFile(process.argv[2], 'utf8')));
  console.log(JSON.stringify(result, null, 2));
  if (result.status !== 'passed') process.exitCode = 1;
}
