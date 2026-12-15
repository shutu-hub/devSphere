import type { UserId, RoomId } from '../../../shared/contracts'

/** Core contact row from contacts.list — production-safe fields only. */
export interface ContactItem {
  uid: UserId
  name: string
  avatar: string
  roomId: RoomId | ''
  groupType: number
  groupName: string
}

export interface ContactInteraction {
  id: string
  dateLabel: string
  title: string
  quote?: string
}

/**
 * Optional enrichment. Never invent these for live API contacts —
 * only fixture / local prefs / future real fields may populate them.
 */
export interface ContactProfileExtras {
  bio?: string
  age?: number
  city?: string
  online?: boolean
  tags?: string[]
  interests?: string[]
  mutualFriendIds?: UserId[]
  interactions?: ContactInteraction[]
  lastContactAt?: string
}

export type ContactRow = ContactItem & ContactProfileExtras

export type ContactCategoryId = 'new' | 'friends' | 'starred' | 'groups' | `tag:${string}`

export type ContactSortMode = 'recent' | 'name'

export interface ContactTagDef {
  id: string
  label: string
  memberIds: UserId[]
}

export interface ContactLocalPrefs {
  accountId: string
  starredIds: UserId[]
  tags: ContactTagDef[]
  /** Fixture demo tags are seeded once; an empty tag list is a valid user choice. */
  seeded?: boolean
}

/** Result of a local tag write (label validation may reject the change). */
export type TagMutationResult =
  | { ok: true; tag: ContactTagDef }
  | { ok: false; error: string }

export interface GroupListItem {
  roomId: RoomId
  name: string
  avatar: string
  memberCount?: number
  lastActiveAt?: string
}

export interface ContactListSection {
  key: string
  label: string
  items: ContactRow[]
}
