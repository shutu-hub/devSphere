import { recoverPending, type PendingRecord, type PendingState } from './model/pending.ts';

const DB_NAME = 'syncwave-chat';
const DB_VERSION = 1;
const STORE = 'pending';
let opening: Promise<IDBDatabase> | null = null;

function openDatabase(): Promise<IDBDatabase> {
  if (opening) return opening;
  opening = new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(STORE)) {
        const store = db.createObjectStore(STORE, { keyPath: ['accountId', 'roomId', 'clientMsgId'] });
        store.createIndex('byAccount', 'accountId', { unique: false });
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('IndexedDB open failed'));
    request.onblocked = () => reject(new Error('IndexedDB is blocked'));
  });
  opening.catch(() => {
    opening = null;
  });
  return opening;
}

function complete(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error ?? new Error('IndexedDB transaction failed'));
    transaction.onabort = () => reject(transaction.error ?? new Error('IndexedDB transaction aborted'));
  });
}

export async function savePendingRecord(record: PendingRecord): Promise<void> {
  const db = await openDatabase();
  const transaction = db.transaction(STORE, 'readwrite');
  const done = complete(transaction);
  transaction.objectStore(STORE).put(record);
  await done;
}

export async function deletePendingRecord(accountId: string, roomId: string, clientMsgId: string): Promise<void> {
  const db = await openDatabase();
  const transaction = db.transaction(STORE, 'readwrite');
  const done = complete(transaction);
  transaction.objectStore(STORE).delete([accountId, roomId, clientMsgId]);
  await done;
}

export async function loadPendingSession(accountId: string, generation: number): Promise<PendingState> {
  const db = await openDatabase();
  const records = await new Promise<PendingRecord[]>((resolve, reject) => {
    const transaction = db.transaction(STORE, 'readonly');
    const request = transaction.objectStore(STORE).index('byAccount').getAll(accountId);
    request.onsuccess = () => resolve((request.result as PendingRecord[]).filter(record => record.accountId === accountId));
    request.onerror = () => reject(request.error ?? new Error('IndexedDB read failed'));
    transaction.onabort = () => reject(transaction.error ?? new Error('IndexedDB read aborted'));
  });
  const recovered = recoverPending(accountId, generation, records);
  if (recovered.changed.length > 0) {
    const transaction = db.transaction(STORE, 'readwrite');
    const done = complete(transaction);
    const store = transaction.objectStore(STORE);
    for (const record of recovered.changed) store.put(record);
    await done;
  }
  return recovered.state;
}
