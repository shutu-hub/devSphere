import { isSnowflakeId } from '../../shared/lib/snowflake-id.ts';

export const RECENT_STICKER_LIMIT = 27;

export type RecentStickerEntry =
  | { kind: 'unicode'; value: string }
  | { kind: 'image'; fileId: string }
  | { kind: 'catalog'; fileId: string; title: string };

const DATABASE = 'syncwave-sticker-recents';
const STORE = 'recent';
const VERSION = 1;

function isEntry(value: unknown): value is RecentStickerEntry {
  if (!value || typeof value !== 'object') return false;
  const record = value as Record<string, unknown>;
  if (record.kind === 'unicode') {
    return typeof record.value === 'string' && record.value.length > 0 &&
      Array.from(record.value).length <= 16;
  }
  if (record.kind === 'image') {
    return isSnowflakeId(record.fileId);
  }
  if (record.kind === 'catalog') {
    return isSnowflakeId(record.fileId) && typeof record.title === 'string' &&
      record.title.trim() !== '' && Array.from(record.title).length <= 40;
  }
  return false;
}

function entryKey(entry: RecentStickerEntry): string {
  return entry.kind === 'unicode' ? `u:${entry.value}` : `i:${entry.fileId}`;
}

export function normalizeRecentEntries(value: unknown): RecentStickerEntry[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const result: RecentStickerEntry[] = [];
  for (const raw of value) {
    if (!isEntry(raw)) continue;
    const cleaned: RecentStickerEntry = raw.kind === 'unicode'
      ? { kind: 'unicode', value: raw.value }
      : raw.kind === 'catalog'
        ? { kind: 'catalog', fileId: raw.fileId, title: raw.title }
        : { kind: 'image', fileId: raw.fileId };
    const key = entryKey(cleaned);
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(cleaned);
    if (result.length >= RECENT_STICKER_LIMIT) break;
  }
  return result;
}

export function pushRecentEntry(
  entries: readonly RecentStickerEntry[],
  entry: RecentStickerEntry,
): RecentStickerEntry[] {
  return normalizeRecentEntries([entry, ...entries]);
}

export function removeRecentEntry(
  entries: readonly RecentStickerEntry[],
  entry: RecentStickerEntry,
): RecentStickerEntry[] {
  const key = entryKey(entry);
  return entries.filter(item => entryKey(item) !== key);
}

function openDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    if (typeof indexedDB === 'undefined') {
      reject(new Error('IndexedDB unavailable'));
      return;
    }
    const request = indexedDB.open(DATABASE, VERSION);
    request.onupgradeneeded = () => {
      const database = request.result;
      if (!database.objectStoreNames.contains(STORE)) {
        database.createObjectStore(STORE, { keyPath: 'accountId' });
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('IndexedDB open failed'));
    request.onblocked = () => reject(new Error('IndexedDB open blocked'));
  });
}

async function readAccount(accountId: string): Promise<RecentStickerEntry[]> {
  const database = await openDatabase();
  try {
    return await new Promise((resolve, reject) => {
      const transaction = database.transaction(STORE, 'readonly');
      const request = transaction.objectStore(STORE).get(accountId);
      request.onsuccess = () => {
        const value = request.result as { items?: unknown } | undefined;
        resolve(normalizeRecentEntries(value?.items));
      };
      request.onerror = () => reject(request.error ?? new Error('IndexedDB read failed'));
      transaction.onabort = () => reject(transaction.error ?? new Error('IndexedDB read aborted'));
    });
  } finally {
    database.close();
  }
}

async function writeAccount(accountId: string, items: RecentStickerEntry[]): Promise<void> {
  const database = await openDatabase();
  try {
    await new Promise<void>((resolve, reject) => {
      const transaction = database.transaction(STORE, 'readwrite');
      transaction.objectStore(STORE).put({ accountId, items: normalizeRecentEntries(items) });
      transaction.oncomplete = () => resolve();
      transaction.onerror = () => reject(transaction.error ?? new Error('IndexedDB write failed'));
      transaction.onabort = () => reject(transaction.error ?? new Error('IndexedDB write aborted'));
    });
  } finally {
    database.close();
  }
}

export async function loadRecentStickers(accountId: string): Promise<RecentStickerEntry[]> {
  if (!accountId) return [];
  return readAccount(accountId);
}

export async function recordRecentSticker(
  accountId: string,
  entry: RecentStickerEntry,
): Promise<RecentStickerEntry[]> {
  if (!accountId) throw new Error('Missing account');
  const current = await readAccount(accountId);
  const next = pushRecentEntry(current, entry);
  await writeAccount(accountId, next);
  return next;
}

export async function removeRecentSticker(
  accountId: string,
  entry: RecentStickerEntry,
): Promise<RecentStickerEntry[]> {
  if (!accountId) throw new Error('Missing account');
  const current = await readAccount(accountId);
  const next = removeRecentEntry(current, entry);
  await writeAccount(accountId, next);
  return next;
}
