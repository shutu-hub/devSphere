import { accountDb } from '../../db'
import type { RichMessageAttachment } from '../../../shared/codec'
import type { Message, MessageContent } from './types'

/**
 * The server contract currently returns only message.type/content, so rich
 * attachment metadata would be lost on history reload. Keep a small
 * account-scoped cache keyed by server/client message id and re-hydrate on
 * history merge. This is a local bridge until the backend echoes attachments.
 */
const CACHE_KEY = 'im.rich.meta'
const MAX_ENTRIES = 120
const TTL_MS = 14 * 24 * 60 * 60 * 1000

type RichCacheEntry = {
  roomId: string
  serverId?: string
  clientMessageId?: string
  text: string
  attachments: RichMessageAttachment[]
  updatedAt: number
}

type RichCacheMap = Record<string, RichCacheEntry>

function readCache(): RichCacheMap {
  if (!accountDb.isOpen()) return {}
  const raw = accountDb.get(CACHE_KEY)
  if (!raw) return {}
  try {
    const parsed = JSON.parse(raw) as unknown
    if (!parsed || typeof parsed !== 'object') return {}
    const out: RichCacheMap = {}
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (!value || typeof value !== 'object') continue
      const item = value as Record<string, unknown>
      if (
        typeof item.roomId !== 'string' ||
        !Array.isArray(item.attachments) ||
        typeof item.updatedAt !== 'number'
      ) {
        continue
      }
      out[key] = {
        roomId: item.roomId,
        serverId: typeof item.serverId === 'string' ? item.serverId : undefined,
        clientMessageId:
          typeof item.clientMessageId === 'string' ? item.clientMessageId : undefined,
        text: typeof item.text === 'string' ? item.text : '',
        attachments: item.attachments as RichMessageAttachment[],
        updatedAt: item.updatedAt
      }
    }
    return out
  } catch {
    return {}
  }
}

function writeCache(map: RichCacheMap): void {
  if (!accountDb.isOpen()) return
  const now = Date.now()
  const entries = Object.entries(map)
    .filter(([, entry]) => now - entry.updatedAt <= TTL_MS)
    .sort(([, a], [, b]) => b.updatedAt - a.updatedAt)
    .slice(0, MAX_ENTRIES)
  accountDb.set(CACHE_KEY, JSON.stringify(Object.fromEntries(entries)))
}

function findEntry(
  map: RichCacheMap,
  ids: { serverId?: string; clientMessageId?: string }
): [string, RichCacheEntry] | null {
  for (const [key, entry] of Object.entries(map)) {
    if (ids.serverId && (key === ids.serverId || entry.serverId === ids.serverId)) {
      return [key, entry]
    }
    if (
      ids.clientMessageId &&
      (key === ids.clientMessageId || entry.clientMessageId === ids.clientMessageId)
    ) {
      return [key, entry]
    }
  }
  return null
}

/** Remember the local rich content so this device can restore it after reload. */
export function rememberRichContent(input: {
  roomId: string
  serverId?: string
  clientMessageId?: string
  content: MessageContent
}): void {
  if (input.content.kind !== 'rich') return
  if (!accountDb.isOpen()) return

  const map = readCache()
  const found = findEntry(map, {
    serverId: input.serverId,
    clientMessageId: input.clientMessageId
  })
  if (found) delete map[found[0]]

  const key =
    input.serverId ||
    input.clientMessageId ||
    `room_${input.roomId}_${Date.now()}`
  map[key] = {
    roomId: input.roomId,
    serverId: input.serverId,
    clientMessageId: input.clientMessageId,
    text: input.content.text,
    attachments: input.content.attachments.map((item) => ({ ...item })),
    updatedAt: Date.now()
  }
  writeCache(map)
}

/** Restore cached attachments for a history/WS message that only has text. */
export function hydrateRichContent<T extends Message>(message: T): T {
  if (message.content.kind === 'rich') return message
  if (message.content.kind !== 'text' && message.content.kind !== 'unsupported') {
    return message
  }

  const hit = findEntry(readCache(), {
    serverId: message.serverId,
    clientMessageId: message.clientMessageId
  })
  if (!hit || hit[1].roomId !== message.roomId) return message

  return {
    ...message,
    content: {
      kind: 'rich',
      text: hit[1].text,
      attachments: hit[1].attachments.map((item) => ({ ...item }))
    }
  }
}

export function clearRichContentForRoom(roomId: string): void {
  if (!accountDb.isOpen()) return
  const map = readCache()
  let changed = false
  for (const [key, entry] of Object.entries(map)) {
    if (entry.roomId === roomId) {
      delete map[key]
      changed = true
    }
  }
  if (changed) writeCache(map)
}
