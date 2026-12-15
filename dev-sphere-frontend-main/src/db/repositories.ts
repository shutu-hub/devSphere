import type { Draft, OutboxItem } from '../features/im/types'
import { accountDb, type DbScope } from './index'
import type { OutboxStorage } from '../features/im/outbox'

export class DbOutboxStorage implements OutboxStorage {
  async load(accountId: string, serviceOrigin: string): Promise<OutboxItem[]> {
    ensureOpen(accountId, serviceOrigin)
    const raw = accountDb.get('outbox')
    if (!raw) return []
    try {
      const parsed = JSON.parse(raw) as OutboxItem[]
      return Array.isArray(parsed) ? parsed : []
    } catch {
      return []
    }
  }

  async save(accountId: string, serviceOrigin: string, items: OutboxItem[]): Promise<void> {
    ensureOpen(accountId, serviceOrigin)
    accountDb.set('outbox', JSON.stringify(items))
  }

  async clear(accountId: string, serviceOrigin: string): Promise<void> {
    ensureOpen(accountId, serviceOrigin)
    accountDb.remove('outbox')
  }
}

export function saveDraft(draft: Draft): void {
  if (!accountDb.isOpen()) return
  accountDb.set(`draft.${draft.roomId}`, JSON.stringify(draft))
}

export function loadDraft(roomId: string): Draft | null {
  if (!accountDb.isOpen()) return null
  const raw = accountDb.get(`draft.${roomId}`)
  if (!raw) return null
  try {
    return JSON.parse(raw) as Draft
  } catch {
    return null
  }
}

export function clearDraft(roomId: string): void {
  if (!accountDb.isOpen()) return
  accountDb.remove(`draft.${roomId}`)
}

export function savePinned(roomIds: string[]): void {
  if (!accountDb.isOpen()) return
  accountDb.set('pinned', JSON.stringify(roomIds))
}

export function loadPinned(): string[] {
  if (!accountDb.isOpen()) return []
  const raw = accountDb.get('pinned')
  if (!raw) return []
  try {
    const parsed = JSON.parse(raw) as string[]
    return Array.isArray(parsed) ? parsed : []
  } catch {
    return []
  }
}

export function saveMuted(roomIds: string[]): void {
  if (!accountDb.isOpen()) return
  accountDb.set('muted', JSON.stringify(roomIds))
}

export function loadMuted(): string[] {
  if (!accountDb.isOpen()) return []
  const raw = accountDb.get('muted')
  if (!raw) return []
  try {
    const parsed = JSON.parse(raw) as string[]
    return Array.isArray(parsed) ? parsed : []
  } catch {
    return []
  }
}

function ensureOpen(accountId: string, serviceOrigin: string): void {
  const scope: DbScope = {
    env: 'desktop',
    serviceOrigin,
    accountId
  }
  if (!accountDb.isOpen()) {
    accountDb.open(scope)
  }
}
