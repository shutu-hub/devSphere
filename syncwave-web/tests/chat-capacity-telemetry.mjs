import { existsSync } from 'node:fs';
import { appendFile } from 'node:fs/promises';
import { setTimeout } from 'node:timers/promises';
import { connectPostgresObserver } from './chat-capacity-observer.mjs';
import { requestFixtureJetStream } from './chat-native-jetstream.mjs';

const port = Number(process.env.SYNCWAVE_CAPACITY_NATS_PORT);
const password = process.env.SYNCWAVE_CAPACITY_NATS_PASSWORD;
const loadReport = process.env.SYNCWAVE_CAPACITY_REPORT;
const runExit = process.env.SYNCWAVE_CAPACITY_RUN_EXIT_PATH;
const target = process.env.SYNCWAVE_CAPACITY_TELEMETRY;
const sampleMs = Number(process.env.SYNCWAVE_CAPACITY_TELEMETRY_SAMPLE_MS ?? 15000);
const samplePendingFrontier = process.env.SYNCWAVE_CAPACITY_TELEMETRY_PENDING_FRONTIER === '1';
if (!Number.isInteger(port) || port < 1024 || port === 24222 || port === 4222 || !password || !loadReport || !target) {
  throw new Error('Use only the isolated fixture stream observer and test artifact paths');
}
if (!Number.isInteger(sampleMs) || sampleMs < 1000 || sampleMs > 60000) {
  throw new Error('Sample interval must be between 1 and 60 seconds');
}

const queryNats = (subject, payload) => requestFixtureJetStream(port, password, subject, payload);

const streams = ['SYNCWAVE_MESSAGE_TO_REDIS', 'SYNCWAVE_MESSAGE_TO_PUSH', 'SYNCWAVE_MESSAGE_TO_PERSIST',
  'SYNCWAVE_MESSAGE_DLQ', 'SYNCWAVE_NOTIFICATION_FANOUT'];
const counters = ['num_pending', 'num_ack_pending', 'num_redelivered'];

async function pendingFrontier(stream, consumers) {
  // Use one extra lookup per busy stream. Last delivered and ACK floor are
  // different for batch consumers, so pending age excludes in-flight records.
  const busiest = consumers.reduce((highest, consumer) =>
    consumer.num_pending > (highest?.num_pending ?? 0) ? consumer : highest, null);
  if (!busiest) return null;
  const filter = busiest.config.filter_subject;
  const firstUndelivered = busiest.delivered.stream_seq + 1;
  if (!filter || !Number.isSafeInteger(firstUndelivered) || firstUndelivered < 1) {
    throw new Error('Pending frontier requires one filter subject and a delivered sequence');
  }
  const result = await queryNats(`$JS.API.STREAM.MSG.GET.${stream}`, { seq: firstUndelivered, next_by_subj: filter });
  const frontier = { consumer: busiest.name, pending: busiest.num_pending, firstUndelivered };
  // The worker can consume and ACK the remaining entries between snapshots.
  if (result.error?.code === 404) return { ...frontier, status: 'no_retained_match' };
  const message = result.message;
  if (message?.subject !== filter || !Number.isSafeInteger(message.seq)
    || message.seq < firstUndelivered || !Number.isFinite(Date.parse(message.time))) {
    throw new Error('Incomplete pending frontier observation');
  }
  const observedAt = new Date();
  return { ...frontier, status: 'observed', sequence: message.seq, enqueuedAt: message.time,
    observedAt: observedAt.toISOString(), ageMs: Math.max(0, observedAt.getTime() - Date.parse(message.time)) };
}

async function stage(stream) {
  const [info, consumers] = await Promise.all([
    queryNats(`$JS.API.STREAM.INFO.${stream}`), queryNats(`$JS.API.CONSUMER.LIST.${stream}`),
  ]);
  if (!info.state || consumers.error || (consumers.total > (consumers.consumers?.length ?? 0))) {
    throw new Error('Incomplete stream observation');
  }
  const items = consumers.consumers ?? [];
  const snapshot = { stream, messages: info.state.messages, bytes: info.state.bytes,
    maxBytes: info.config.max_bytes, oldestRetainedAt: info.state.first_ts,
    ...Object.fromEntries(counters.map(key => [key, items.reduce((sum, item) => sum + item[key], 0)])) };
  if (samplePendingFrontier) snapshot.pendingFrontier = await pendingFrontier(stream, items);
  return snapshot;
}

const postgres = connectPostgresObserver();
try {
  const until = Date.now() + 18 * 60 * 1000;
  for (;;) {
    const terminal = existsSync(loadReport) || Boolean(runExit && existsSync(runExit));
    const measuredAt = new Date().toISOString();
    try {
      const [rows, nats] = await Promise.all([
        postgres.query(`SELECT json_build_object(
          'activity', (SELECT json_agg(row_to_json(backend_counts)) FROM (
            SELECT coalesce(state,'unknown') AS state,
                   coalesce(wait_event_type,'none') AS wait,
                   coalesce(wait_event,'none') AS event, count(*) AS connections
            FROM pg_stat_activity WHERE datname = current_database() GROUP BY 1, 2, 3 ORDER BY 1, 2, 3
          ) backend_counts),
          'commits', (SELECT xact_commit FROM pg_stat_database WHERE datname = current_database()),
          'notificationOutboxPending', (SELECT count(*) FROM outbox_events
            WHERE status = 'pending' AND event_type = 'notification.message_fanout'))`),
        Promise.all(streams.map(stage)),
      ]);
      const { activity: pg, commits, notificationOutboxPending } = JSON.parse(rows[0][0]);
      await appendFile(target, `${JSON.stringify({ measuredAt, pg, commits, notificationOutboxPending, nats })}\n`);
    } catch (error) {
      await appendFile(target, `${JSON.stringify({ measuredAt, unavailable: error.message })}\n`);
    }
    if (terminal || Date.now() >= until) break;
    await setTimeout(sampleMs);
  }
} finally {
  postgres.close();
}
