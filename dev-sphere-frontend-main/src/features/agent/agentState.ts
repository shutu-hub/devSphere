import type { ActivityDraft, DraftSnapshot, DraftVersion } from './types'
import { isDraftEqual } from './mappers'

export type DraftSaveOutcome =
  | { ok: true; draft: ActivityDraft; version: DraftVersion }
  | { ok: false; draft: ActivityDraft; error: string }

/** JSON clone avoids DataCloneError on Vue reactive proxies. */
function cloneSnapshot(snapshot: DraftSnapshot): DraftSnapshot {
  return JSON.parse(JSON.stringify(snapshot)) as DraftSnapshot
}

export function markDraftDirty(draft: ActivityDraft, patch: Partial<DraftSnapshot>): ActivityDraft {
  return {
    ...draft,
    dirty: true,
    status: draft.status === 'saving' ? 'saving' : 'draft',
    snapshot: { ...draft.snapshot, ...patch },
    updatedAt: Date.UTC(2026, 10, 27, 9, 45, 0)
  }
}

export function beginSaving(draft: ActivityDraft): ActivityDraft {
  return { ...draft, status: 'saving' }
}

export function applySaveSuccess(
  draft: ActivityDraft,
  versionId: string,
  summary: string,
  createdBy: string
): DraftSaveOutcome {
  const version: DraftVersion = {
    id: versionId,
    draftId: draft.id,
    createdAt: Date.UTC(2026, 10, 27, 9, 50, 0),
    createdBy,
    summary,
    snapshot: cloneSnapshot(draft.snapshot)
  }
  const next: ActivityDraft = {
    ...draft,
    dirty: false,
    status: 'saved',
    currentVersionId: version.id,
    versions: [...draft.versions, version],
    updatedAt: version.createdAt
  }
  return { ok: true, draft: next, version }
}

export function applySaveFailure(draft: ActivityDraft, error: string): DraftSaveOutcome {
  return {
    ok: false,
    draft: { ...draft, status: 'failed', dirty: true },
    error
  }
}

export function restoreVersion(
  draft: ActivityDraft,
  versionId: string,
  confirmed: boolean
): { draft: ActivityDraft; restored: boolean; reason?: string } {
  if (!confirmed) {
    return { draft, restored: false, reason: '需要用户确认后才能恢复历史版本' }
  }
  const version = draft.versions.find((v) => v.id === versionId)
  if (!version) {
    return { draft, restored: false, reason: '版本不存在' }
  }
  if (isDraftEqual(draft.snapshot, version.snapshot) && !draft.dirty) {
    return {
      draft: { ...draft, currentVersionId: version.id },
      restored: true
    }
  }
  return {
    draft: {
      ...draft,
      snapshot: cloneSnapshot(version.snapshot),
      currentVersionId: version.id,
      dirty: true,
      status: 'draft',
      updatedAt: Date.UTC(2026, 10, 27, 9, 55, 0)
    },
    restored: true
  }
}

export function shouldWarnUnsaved(draft: ActivityDraft | null): boolean {
  return Boolean(draft?.dirty)
}
