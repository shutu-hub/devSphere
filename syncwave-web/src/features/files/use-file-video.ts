import { useCallback, useEffect, useState } from 'react';
import { desktop, type FileContext, type FileError } from '../../shared/api/desktop';
import type { SafeVideoMime } from '../../shared/lib/file-content';
import { createClientMsgId } from '../../shared/lib/random-id';

export type FileVideoState =
  | { status: 'idle' }
  | { status: 'loading' }
  | { status: 'ready'; url: string; mime: SafeVideoMime; size: number }
  | { status: 'error'; error: FileError };

type LoadedState =
  | { key: string; status: 'ready'; url: string; mime: SafeVideoMime; size: number }
  | { key: string; status: 'error'; error: FileError };

export function useFileVideo({
  fileId,
  context,
  enabled = true,
}: {
  fileId: string | null | undefined;
  context: FileContext;
  enabled?: boolean;
}) {
  const [state, setState] = useState<LoadedState | null>(null);
  const [retryToken, setRetryToken] = useState(0);
  const contextSerialized = JSON.stringify(context);
  const activeKey = `${contextSerialized}|${fileId ?? ''}|${enabled ? '1' : '0'}|${retryToken}`;

  useEffect(() => {
    let cancelled = false;
    let currentUrl: string | null = null;
    if (!enabled || !fileId) return () => {};
    const operationId = createClientMsgId();
    void desktop().files.readVideo({
      operationId,
      fileId,
      context: JSON.parse(contextSerialized) as FileContext,
    }).then(result => {
      if (cancelled) return;
      if (!result.ok) {
        setState({ key: activeKey, status: 'error', error: result.error });
        return;
      }
      try {
        const blob = new Blob([result.bytes], { type: result.mime });
        currentUrl = URL.createObjectURL(blob);
        setState({ key: activeKey, status: 'ready', url: currentUrl, mime: result.mime, size: result.size });
      } catch {
        setState({ key: activeKey, status: 'error', error: { code: 'invalid_response', message: '视频无法播放。' } });
      }
    }).catch(() => {
      if (!cancelled) {
        setState({ key: activeKey, status: 'error', error: { code: 'invalid_response', message: '视频无法播放。' } });
      }
    });
    return () => {
      cancelled = true;
      if (currentUrl) URL.revokeObjectURL(currentUrl);
      void desktop().files.cancelOperation(operationId).catch(() => {});
    };
  }, [activeKey, contextSerialized, enabled, fileId]);

  const retry = useCallback(() => {
    setRetryToken(value => value + 1);
  }, []);

  if (!enabled || !fileId) return { status: 'idle' as const, retry };
  if (!state || state.key !== activeKey) return { status: 'loading' as const, retry };
  if (state.status === 'error') return { status: 'error' as const, error: state.error, retry };
  return { status: 'ready' as const, url: state.url, mime: state.mime, size: state.size, retry };
}
