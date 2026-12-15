import type { RoomId } from './types'

export interface ReadTrackerInput {
  roomId: RoomId | null
  windowFocused: boolean
  documentVisible: boolean
  appForeground: boolean
  /** localKeys currently intersecting the viewport */
  visibleLocalKeys: string[]
}

export interface LocalReadMark {
  roomId: RoomId
  localKeys: string[]
  markedAt: number
  /** Server confirmation is unavailable without a dedicated read API. */
  serverConfirmed: false
}

/**
 * Active conversation ≠ read. Combine foreground, visibility, room, and viewport.
 * Backend history queries have read side-effects — do not use them as a silent read API.
 */
export function computeLocalReadMark(input: ReadTrackerInput): LocalReadMark | null {
  if (!input.roomId) return null
  if (!input.appForeground || !input.windowFocused || !input.documentVisible) return null
  if (input.visibleLocalKeys.length === 0) return null

  return {
    roomId: input.roomId,
    localKeys: [...input.visibleLocalKeys],
    markedAt: Date.now(),
    serverConfirmed: false
  }
}

export function shouldSuppressUnreadBadge(
  roomId: RoomId,
  activeRoomId: RoomId | null,
  localRead: LocalReadMark | null
): boolean {
  if (activeRoomId !== roomId) return false
  return localRead?.roomId === roomId
}
