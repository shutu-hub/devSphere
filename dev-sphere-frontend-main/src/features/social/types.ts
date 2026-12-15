export type Capability<T> =
  | { status: 'available'; data: T }
  | { status: 'unavailable' | 'unsupported'; reason?: string }
  | { status: 'fixture'; data: T; label: string }

export type SocialIntent = 'interest' | 'dating' | 'activity' | 'peer'
export type ExperienceStageId = 'photo' | 'story' | 'chat'

export interface DiscoveryFilters {
  intent: SocialIntent
  query: string
  plan: string
  city: string
  time: string
  preference: string
}

export interface StarMapNode {
  userId: string
  name: string
  tags: string[]
  x: number
  y: number
  isSelf?: boolean
}

export interface DiscoveryPerson {
  userId: string
  name: string
  age: number
  city: string
  bio: string
  tags: string[]
  avatarUrl: string
  photoUrl: string
  reason: string
  plan: string
  intent: SocialIntent
  experienceId: string | null
  node: StarMapNode
}

export interface PublicStory {
  id: string
  title: string
  body: string
  source: string
}

export interface PublicQa {
  id: string
  question: string
  answer: string
}

export interface PublicPhoto {
  id: string
  url: string
  caption: string
}

export const PUBLIC_PROFILE_FIELDS = [
  'userId',
  'name',
  'age',
  'city',
  'bio',
  'tags',
  'avatarUrl',
  'coverUrl',
  'photos',
  'stories',
  'qa',
  'interests',
  'audio',
  'plan',
  'fragmentCount',
  'isSelf'
] as const

export type PublicProfileField = (typeof PUBLIC_PROFILE_FIELDS)[number]

export interface PublicAudio {
  durationLabel: string
  available: boolean
}

export interface PublicProfile {
  userId: string
  name: string
  age: number
  city: string
  bio: string
  tags: string[]
  avatarUrl: string
  coverUrl: string
  photos: PublicPhoto[]
  stories: PublicStory[]
  qa: PublicQa[]
  interests: string[]
  audio: PublicAudio
  plan: string
  fragmentCount: number
  isSelf: boolean
  /** Real IM account (auth user detail) — absent for social fixture profiles. */
  username?: string
  /** 0 unknown / 1 male / 2 female. */
  gender?: number
}

export interface HostCitation {
  label: string
  storyId?: string
}

export interface HostMessage {
  id: string
  role: 'user' | 'host'
  text: string
  citations: HostCitation[]
  pending?: boolean
}

export interface HostTopic {
  id: string
  label: string
}

export interface HostReply {
  text: string
  citations: HostCitation[]
  followUps: string[]
}

export interface ExperienceParticipant {
  userId: string
  name: string
  avatarUrl: string
  joined: boolean
  photoUrl: string
  photoCaption: string
  story: string
  audioLabel: string
}

export interface ExperienceRecord {
  id: string
  title: string
  prompt: string
  stage: ExperienceStageId
  self: ExperienceParticipant
  peer: ExperienceParticipant
  bothJoined: boolean
  continueRoomId: string | null
}

export interface ContactAccess {
  userId: string
  roomId: string
}

/** Locally known identity (e.g. from a chat message) used when no profile is stored. */
export type ProfileHint = {
  name?: string
  avatar?: string
}