import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import type { UserId } from '../../shared/contracts'
import type {
  ContactLocalPrefs,
  ContactTagDef,
  TagMutationResult
} from '../features/contacts/types'
import {
  FIXTURE_DEFAULT_STARRED,
  FIXTURE_DEFAULT_TAGS
} from '../features/contacts/fixtureProfiles'
import { getPlatform } from '../platform'
import { useSessionStore } from './sessionStore'

const STORAGE_PREFIX = 'ds.contacts.prefs.v1:'

/** Local tags are user-authored shortcuts, not full folders — keep them short. */
const TAG_LABEL_MAX_LENGTH = 12

function emptyPrefs(accountId: string): ContactLocalPrefs {
  return { accountId, starredIds: [], tags: [] }
}

function readPrefs(accountId: string): ContactLocalPrefs {
  if (!accountId) return emptyPrefs('')
  try {
    const raw = localStorage.getItem(STORAGE_PREFIX + accountId)
    if (!raw) return emptyPrefs(accountId)
    const parsed = JSON.parse(raw) as ContactLocalPrefs
    if (!parsed || parsed.accountId !== accountId) return emptyPrefs(accountId)
    return {
      accountId,
      starredIds: Array.isArray(parsed.starredIds) ? parsed.starredIds.map(String) : [],
      tags: Array.isArray(parsed.tags)
        ? parsed.tags.map((t) => ({
            id: String(t.id),
            label: String(t.label),
            memberIds: Array.isArray(t.memberIds) ? t.memberIds.map(String) : []
          }))
        : [],
      seeded: parsed.seeded === true
    }
  } catch {
    return emptyPrefs(accountId)
  }
}

function writePrefs(prefs: ContactLocalPrefs): void {
  if (!prefs.accountId) return
  try {
    localStorage.setItem(STORAGE_PREFIX + prefs.accountId, JSON.stringify(prefs))
  } catch {
    // Ignore quota / private mode failures — prefs stay in-memory.
  }
}

export const useContactPreferenceStore = defineStore('desktop-contact-prefs', () => {
  const accountId = ref('')
  const starredIds = ref<UserId[]>([])
  const tags = ref<ContactTagDef[]>([])
  const hydrated = ref(false)
  /** Demo tags were seeded for this account (fixture only, once). */
  const seeded = ref(false)
  /** True when prefs are local-only (not synced across devices). */
  const localOnly = true

  const starredSet = computed(() => new Set(starredIds.value))

  function applyPrefs(prefs: ContactLocalPrefs): void {
    accountId.value = prefs.accountId
    starredIds.value = [...prefs.starredIds]
    tags.value = prefs.tags.map((t) => ({ ...t, memberIds: [...t.memberIds] }))
    seeded.value = prefs.seeded === true
  }

  function persist(): void {
    writePrefs({
      accountId: accountId.value,
      starredIds: [...starredIds.value],
      tags: tags.value.map((t) => ({ ...t, memberIds: [...t.memberIds] })),
      seeded: seeded.value
    })
  }

  function hydrateForAccount(nextAccountId: string): void {
    const id = nextAccountId || ''
    const existing = readPrefs(id)
    const isFixture = getPlatform().kind === 'fixture'
    // Seed demo tags once: an intentionally empty tag list must survive reloads.
    if (!existing.seeded && isFixture && id) {
      applyPrefs({
        accountId: id,
        starredIds: existing.starredIds.length ? existing.starredIds : [...FIXTURE_DEFAULT_STARRED],
        tags: existing.tags.length
          ? existing.tags
          : FIXTURE_DEFAULT_TAGS.map((t) => ({ ...t, memberIds: [...t.memberIds] })),
        seeded: true
      })
      persist()
    } else {
      applyPrefs(existing.accountId ? { ...existing, seeded: true } : { ...emptyPrefs(id), seeded: true })
    }
    hydrated.value = true
  }

  function ensureHydrated(): void {
    const session = useSessionStore()
    const id = session.snapshot.user?.id ?? ''
    if (!hydrated.value || accountId.value !== id) {
      hydrateForAccount(id)
    }
  }

  function isStarred(uid: UserId): boolean {
    return starredSet.value.has(uid)
  }

  function toggleStarred(uid: UserId): void {
    ensureHydrated()
    if (starredSet.value.has(uid)) {
      starredIds.value = starredIds.value.filter((id) => id !== uid)
    } else {
      starredIds.value = [...starredIds.value, uid]
    }
    persist()
  }

  function tagMemberCount(tagId: string): number {
    return tags.value.find((t) => t.id === tagId)?.memberIds.length ?? 0
  }

  function membersOfTag(tagId: string): UserId[] {
    return tags.value.find((t) => t.id === tagId)?.memberIds ?? []
  }

  /* -------------------------------------------------------- tag management */

  function normalizeLabel(raw: string): string {
    return raw.trim().replace(/\s+/g, ' ')
  }

  function uniqueIds(ids: readonly UserId[]): UserId[] {
    return [...new Set(ids.map(String))]
  }

  function generateTagId(): string {
    return `tag-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`
  }

  /** Shared label validation for create/rename (case-insensitive uniqueness). */
  function validateLabel(label: string, exceptId?: string): string | null {
    if (!label) return '标签名称不能为空'
    if (label.length > TAG_LABEL_MAX_LENGTH) {
      return `标签名称最多 ${TAG_LABEL_MAX_LENGTH} 个字`
    }
    const key = label.toLowerCase()
    const clash = tags.value.some((t) => t.id !== exceptId && t.label.toLowerCase() === key)
    return clash ? `标签“${label}”已存在` : null
  }

  function tagById(tagId: string): ContactTagDef | undefined {
    return tags.value.find((t) => t.id === tagId)
  }

  /** Labels the given contact belongs to (used for list/detail chips). */
  function labelsOf(uid: UserId): string[] {
    return tags.value.filter((t) => t.memberIds.includes(uid)).map((t) => t.label)
  }

  function isMemberOf(tagId: string, uid: UserId): boolean {
    return membersOfTag(tagId).includes(uid)
  }

  function createTag(label: string, memberIds: readonly UserId[] = []): TagMutationResult {
    ensureHydrated()
    const next = normalizeLabel(label)
    const error = validateLabel(next)
    if (error) return { ok: false, error }
    const tag: ContactTagDef = {
      id: generateTagId(),
      label: next,
      memberIds: uniqueIds(memberIds)
    }
    tags.value = [...tags.value, tag]
    persist()
    return { ok: true, tag }
  }

  function renameTag(tagId: string, label: string): TagMutationResult {
    ensureHydrated()
    const target = tagById(tagId)
    if (!target) return { ok: false, error: '标签不存在' }
    const next = normalizeLabel(label)
    const error = validateLabel(next, tagId)
    if (error) return { ok: false, error }
    const updated: ContactTagDef = { ...target, label: next }
    tags.value = tags.value.map((t) => (t.id === tagId ? updated : t))
    persist()
    return { ok: true, tag: updated }
  }

  function deleteTag(tagId: string): void {
    ensureHydrated()
    if (!tags.value.some((t) => t.id === tagId)) return
    tags.value = tags.value.filter((t) => t.id !== tagId)
    persist()
  }

  function setTagMembers(tagId: string, memberIds: readonly UserId[]): void {
    ensureHydrated()
    if (!tagById(tagId)) return
    const next = uniqueIds(memberIds)
    tags.value = tags.value.map((t) => (t.id === tagId ? { ...t, memberIds: next } : t))
    persist()
  }

  function toggleTagMember(tagId: string, uid: UserId): void {
    const members = new Set(membersOfTag(tagId))
    if (members.has(uid)) members.delete(uid)
    else members.add(uid)
    setTagMembers(tagId, [...members])
  }

  watch(
    () => useSessionStore().snapshot.user?.id,
    (id) => {
      hydrateForAccount(id ?? '')
    }
  )

  return {
    accountId,
    starredIds,
    tags,
    hydrated,
    localOnly,
    starredSet,
    ensureHydrated,
    hydrateForAccount,
    isStarred,
    toggleStarred,
    tagMemberCount,
    membersOfTag,
    tagById,
    labelsOf,
    isMemberOf,
    createTag,
    renameTag,
    deleteTag,
    setTagMembers,
    toggleTagMember,
    persist
  }
})
