import { tryIdString } from '../../../shared/codec'
import {
  PUBLIC_PROFILE_FIELDS,
  type DiscoveryPerson,
  type PublicProfile,
  type SocialIntent
} from './types'

const INTENTS: readonly SocialIntent[] = ['interest', 'dating', 'activity', 'peer']

export function asUserId(value: unknown): string | null {
  const id = tryIdString(value)
  return id && id.length > 0 ? id : null
}

export function asIntent(value: unknown): SocialIntent {
  return INTENTS.includes(value as SocialIntent) ? (value as SocialIntent) : 'interest'
}

export function pickPublicProfile(input: Record<string, unknown>, selfId: string): PublicProfile | null {
  const userId = asUserId(input.userId)
  if (!userId) return null
  const allowed = new Set<string>(PUBLIC_PROFILE_FIELDS)
  const cleaned: Record<string, unknown> = {}
  for (const [key, value] of Object.entries(input)) {
    if (allowed.has(key)) cleaned[key] = value
  }
  const name = typeof cleaned.name === 'string' ? cleaned.name : ''
  if (!name) return null
  return {
    userId,
    name,
    age: typeof cleaned.age === 'number' ? cleaned.age : 0,
    city: typeof cleaned.city === 'string' ? cleaned.city : '',
    bio: typeof cleaned.bio === 'string' ? cleaned.bio : '',
    tags: Array.isArray(cleaned.tags) ? cleaned.tags.map(String) : [],
    avatarUrl: typeof cleaned.avatarUrl === 'string' ? cleaned.avatarUrl : '',
    coverUrl: typeof cleaned.coverUrl === 'string' ? cleaned.coverUrl : '',
    photos: Array.isArray(cleaned.photos) ? (cleaned.photos as PublicProfile['photos']) : [],
    stories: Array.isArray(cleaned.stories) ? (cleaned.stories as PublicProfile['stories']) : [],
    qa: Array.isArray(cleaned.qa) ? (cleaned.qa as PublicProfile['qa']) : [],
    interests: Array.isArray(cleaned.interests) ? cleaned.interests.map(String) : [],
    audio:
      cleaned.audio && typeof cleaned.audio === 'object'
        ? (cleaned.audio as PublicProfile['audio'])
        : { durationLabel: '', available: false },
    plan: typeof cleaned.plan === 'string' ? cleaned.plan : '',
    fragmentCount: typeof cleaned.fragmentCount === 'number' ? cleaned.fragmentCount : 0,
    isSelf: userId === selfId
  }
}

export function assertNoPrivateFields(input: Record<string, unknown>): string[] {
  const allowed = new Set<string>(PUBLIC_PROFILE_FIELDS)
  return Object.keys(input).filter((key) => !allowed.has(key))
}

export function personMatchesFilters(
  person: DiscoveryPerson,
  filters: {
    intent: SocialIntent
    query: string
    plan: string
    city: string
  }
): boolean {
  if (person.node.isSelf) return true
  if (filters.intent && person.intent !== filters.intent) return false
  const q = filters.query.trim().toLowerCase()
  if (q) {
    const hay = `${person.name} ${person.bio} ${person.tags.join(' ')} ${person.plan}`.toLowerCase()
    if (!hay.includes(q)) return false
  }
  if (filters.city && person.city !== filters.city) return false
  if (filters.plan) {
    const planHit =
      person.plan.includes(filters.plan) ||
      person.tags.some((t) => t.includes('街拍') || t.includes('摄影') || t.includes('漫步') || t.includes('书店'))
    if (filters.plan === '周末街拍' && !planHit && !person.plan.includes('街拍')) return false
  }
  return true
}