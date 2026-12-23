import { ChatApiError } from '../../shared/api/chat';
import { useChatStore } from '../chat/chat-store';
import { isProtocolBlocked } from '../chat/model/connection';
import { errorText } from '../chat/format';
import type { AuthoritativeSegment } from '../chat/model/sync';
import { chatSession } from '../chat/session-runtime';

export type RelationWriteOutcome<T> =
  | { ok: true; result: T; confirmError: null }
  | { ok: true; result: T; confirmError: unknown }
  | { ok: false; error: unknown };

/**
 * A relation/collection write is never used to patch the authoritative TanStack
 * Query collections. The write response is feedback only; the collections
 * change after a post-write complete /sync round. A local guard disables
 * conflicting actions until that round confirms.
 */
export async function runRelationWrite<T>(options: {
  key: string;
  targetId: string | null;
  segments: AuthoritativeSegment[];
  blocksSending?: boolean;
  write: () => Promise<T>;
}): Promise<RelationWriteOutcome<T>> {
  if (isProtocolBlocked(useChatStore.getState().connection)) {
    return {
      ok: false,
      error: new ChatApiError({
        code: 'protocol_mismatch',
        message: '当前客户端与服务版本不兼容，请更新后重试。',
        status: 0,
      }),
    };
  }
  const blocksSending = options.blocksSending ?? true;
  useChatStore.getState().setGuard({
    key: options.key,
    targetId: options.targetId,
    state: 'pending',
    segments: options.segments,
    blocksSending,
  });
  let result: T;
  try {
    result = await options.write();
  } catch (error) {
    useChatStore.getState().clearGuard(options.key);
    if (error instanceof ChatApiError && [403, 404, 409].includes(error.status)) {
      // The client's relation view may be stale: converge through a real sync
      // round without retrying the rejected write.
      void chatSession.confirmAuthoritative(options.segments).catch(() => {});
    }
    return { ok: false, error };
  }
  try {
    await chatSession.confirmAuthoritative(options.segments);
    useChatStore.getState().clearGuard(options.key);
    return { ok: true, result, confirmError: null };
  } catch (confirmError) {
    useChatStore.getState().failGuard(options.key, errorText(confirmError));
    return { ok: true, result, confirmError };
  }
}

export async function retryGuard(key: string, segments: AuthoritativeSegment[]): Promise<void> {
  if (!useChatStore.getState().guards[key]) return;
  try {
    await chatSession.confirmAuthoritative(segments);
    useChatStore.getState().clearGuard(key);
  } catch (error) {
    useChatStore.getState().failGuard(key, errorText(error));
  }
}

export function refreshSegments(segments: AuthoritativeSegment[]): Promise<void> {
  return chatSession.confirmAuthoritative(segments);
}
