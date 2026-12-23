import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { setTimeout } from 'node:timers/promises';

// This client is read-only and stays connected throughout the window. Each
// arrival timestamp is the first sighting of a committed row on the observer.
export function connectPostgresObserver() {
  const executable = process.env.SYNCWAVE_CAPACITY_PSQL;
  if (!executable || !process.env.PGHOST || !process.env.PGPORT || !process.env.PGUSER || !process.env.PGDATABASE) {
    throw new Error('Configure a read-only psql connection to the capacity fixture');
  }
  if (process.env.PGHOST !== '127.0.0.1' || process.env.PGPORT === '25432' || process.env.PGPORT === '5432') {
    throw new Error('Capacity observer requires an isolated loopback database');
  }
  const child = spawn(executable, ['-qXAtw', '-F', '\t', '-v', 'ON_ERROR_STOP=1'], {
    stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true,
    env: { ...process.env, PGOPTIONS: '-c default_transaction_read_only=on -c statement_timeout=5500' },
  });
  const lineReader = createInterface({ input: child.stdout });
  let pending = null;
  let closed = false;
  const END = 'syncwave_observer_query_complete';

  function fail(error) {
    closed = true;
    pending?.reject(error);
    pending = null;
  }
  child.once('error', fail);
  child.stdin.on('error', fail);
  child.once('exit', code => fail(new Error(`Database observer exited (${code})`)));
  // Postgres diagnostics can include connection details. The test reports the
  // command and exit code without forwarding stderr or credentials.
  child.stderr.resume();
  lineReader.on('line', line => {
    if (!pending) return;
    if (line === END) {
      const query = pending;
      pending = null;
      query.resolve(query.rows);
    } else {
      pending.rows.push(line.split('\t'));
    }
  });

  return {
    async query(sql) {
      if (closed || pending) throw new Error('Database observer is closed or already reading');
      let timer;
      try {
        return await new Promise((resolve, reject) => {
          pending = { resolve, reject, rows: [] };
          timer = setTimeoutCallback(() => {
            fail(new Error('Database observer timed out'));
            child.kill();
          }, 8000);
          child.stdin.write(`${sql};\n\\echo ${END}\n`);
        });
      } finally {
        clearTimeout(timer);
      }
    },
    close() {
      if (!closed) child.stdin.end();
      lineReader.close();
    },
  };
}

// Keep the awaited timer and the cancellable deadline separate.
const setTimeoutCallback = globalThis.setTimeout;

export async function observeCommits(postgres, rooms, onCommit, stopped, initialSequences = new Map()) {
  const cursors = new Map(rooms.map(id => [id, initialSequences.get(id) ?? 0]));
  for (const [id, seq] of cursors) {
    if (!/^[1-9][0-9]{0,18}$/.test(id)) throw new Error('Invalid fixture room ID');
    if (!Number.isSafeInteger(seq) || seq < 0) throw new Error('Invalid fixture sequence');
  }
  while (!stopped()) {
    const bounds = [...cursors].map(([id, seq]) => `(${id}::bigint, ${seq}::bigint)`).join(',');
    const rows = await postgres.query(`WITH cursor(room_id, seq) AS (VALUES ${bounds})
      SELECT m.room_id, m.room_seq, m.id, m.client_msg_id, m.sender_id, m.content_type
      FROM cursor c JOIN messages m ON m.room_id = c.room_id AND m.room_seq > c.seq
      ORDER BY m.room_id, m.room_seq`);
    const observedAt = performance.now();
    for (const [roomId, rawSeq, messageId, clientId, senderId, contentType] of rows) {
      const seq = Number(rawSeq);
      if (!Number.isSafeInteger(seq) || seq <= 0 || !cursors.has(roomId)) {
        throw new Error('Malformed persisted history returned by the observer');
      }
      if (seq !== cursors.get(roomId) + 1) throw new Error('Persisted room sequence skipped or repeated');
      cursors.set(roomId, seq);
      onCommit({ roomId, seq, messageId, clientId, senderId, contentType, observedAt });
    }
    await setTimeout(45);
  }
}
