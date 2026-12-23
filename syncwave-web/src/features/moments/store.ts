import { create } from 'zustand';
import type { FileError } from '../../shared/api/desktop';
import type { MomentMediaKind, MomentVisibility } from '../../shared/api/moments-types';
import { createClientMsgId } from '../../shared/lib/random-id.ts';

export type DraftMediaStatus = 'picking' | 'uploading' | 'processing' | 'ready' | 'failed';

export type DraftMedia = {
  localId: string;
  kind: MomentMediaKind;
  uploadId: string;
  status: DraftMediaStatus;
  localName: string | null;
  localSize: number;
  sent: number;
  total: number;
  fileId: string | null;
  error: FileError | null;
  retryable: boolean;
};

export type ComposerDraft = {
  text: string;
  visibility: MomentVisibility;
  targetIds: string[];
  media: DraftMedia[];
  clientMomentId: string;
};

export type MediaViewerState = {
  momentId: string;
  fileId: string;
  kind: MomentMediaKind;
};

function emptyDraft(): ComposerDraft {
  return {
    text: '',
    visibility: 'friends',
    targetIds: [],
    media: [],
    clientMomentId: createClientMsgId(),
  };
}

type MomentsUiState = {
  accountId: string | null;
  draft: ComposerDraft;
  viewer: MediaViewerState | null;
  startAccount(accountId: string): void;
  stopSession(): void;
  setText(text: string): void;
  setVisibility(visibility: MomentVisibility): void;
  setTargetIds(targetIds: string[]): void;
  addMedia(media: DraftMedia): void;
  updateMedia(localId: string, patch: Partial<DraftMedia>): void;
  removeMedia(localId: string): void;
  moveMedia(localId: string, direction: -1 | 1): void;
  resetClientMomentId(): void;
  clearDraft(): void;
  openViewer(viewer: MediaViewerState): void;
  closeViewer(): void;
};

export const useMomentsStore = create<MomentsUiState>(set => ({
  accountId: null,
  draft: emptyDraft(),
  viewer: null,
  startAccount: accountId => set(state => {
    if (state.accountId === accountId) return {};
    return { accountId, draft: emptyDraft(), viewer: null };
  }),
  stopSession: () => set({ accountId: null, draft: emptyDraft(), viewer: null }),
  setText: text => set(state => ({ draft: { ...state.draft, text } })),
  setVisibility: visibility => set(state => ({
    draft: {
      ...state.draft,
      visibility,
      targetIds: visibility === 'selected' || visibility === 'excluded' ? state.draft.targetIds : [],
    },
  })),
  setTargetIds: targetIds => set(state => ({ draft: { ...state.draft, targetIds } })),
  addMedia: media => set(state => ({ draft: { ...state.draft, media: [...state.draft.media, media] } })),
  updateMedia: (localId, patch) => set(state => ({
    draft: {
      ...state.draft,
      media: state.draft.media.map(item => item.localId === localId ? { ...item, ...patch } : item),
    },
  })),
  removeMedia: localId => set(state => ({
    draft: { ...state.draft, media: state.draft.media.filter(item => item.localId !== localId) },
  })),
  moveMedia: (localId, direction) => set(state => {
    const index = state.draft.media.findIndex(item => item.localId === localId);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= state.draft.media.length) return {};
    const media = [...state.draft.media];
    const [item] = media.splice(index, 1);
    if (!item) return {};
    media.splice(target, 0, item);
    return { draft: { ...state.draft, media } };
  }),
  resetClientMomentId: () => set(state => ({
    draft: { ...state.draft, clientMomentId: createClientMsgId() },
  })),
  clearDraft: () => set(state => ({ draft: emptyDraft(), viewer: state.viewer })),
  openViewer: viewer => set({ viewer }),
  closeViewer: () => set({ viewer: null }),
}));
