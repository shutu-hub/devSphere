import { useCallback, useEffect, useRef, useState } from 'react';
import {
  desktop,
  type FileError,
  type FileView,
  type UploadEvent,
  type UploadTarget,
} from '../../shared/api/desktop';
import { createClientMsgId } from '../../shared/lib/random-id';

export type UploadPhase = 'idle' | 'picking' | 'uploading' | 'processing' | 'ready' | 'failed';

export type FileUploadState = {
  phase: UploadPhase;
  uploadId: string | null;
  target: UploadTarget | null;
  local: { name: string; size: number } | null;
  sent: number;
  total: number;
  file: FileView | null;
  error: FileError | null;
  retryable: boolean;
};

function idleState(): FileUploadState {
  return {
    phase: 'idle',
    uploadId: null,
    target: null,
    local: null,
    sent: 0,
    total: 0,
    file: null,
    error: null,
    retryable: false,
  };
}

export function useFileUpload() {
  const [upload, setUpload] = useState<FileUploadState>(idleState);
  const uploadRef = useRef(upload);
  const uploadIdRef = useRef<string | null>(null);
  const aliveRef = useRef(true);

  useEffect(() => {
    uploadRef.current = upload;
  }, [upload]);

  useEffect(() => {
    aliveRef.current = true;
    const unsubscribe = desktop().files.onUpload((event: UploadEvent) => {
      const uploadId = uploadIdRef.current;
      if (!uploadId || !event || event.uploadId !== uploadId) return;
      setUpload(previous => {
        if (previous.uploadId !== uploadId) return previous;
        if (event.type === 'progress') {
          const sent = Math.max(0, Math.min(event.sent, event.total));
          return {
            ...previous,
            sent,
            total: event.total,
            phase: sent >= event.total ? 'processing' : 'uploading',
          };
        }
        if (event.type === 'ready') {
          return {
            ...previous,
            phase: 'ready',
            file: event.file,
            sent: event.file.size,
            total: event.file.size,
            error: null,
            retryable: false,
          };
        }
        if (event.type === 'failed') {
          return {
            ...previous,
            phase: 'failed',
            error: event.error,
            retryable: event.retryable,
          };
        }
        if (event.type === 'cancelled') {
          uploadIdRef.current = null;
          return idleState();
        }
        return previous;
      });
    });
    return () => {
      aliveRef.current = false;
      unsubscribe();
      const uploadId = uploadIdRef.current;
      uploadIdRef.current = null;
      if (uploadId) void desktop().files.cancelUpload(uploadId).catch(() => {});
    };
  }, []);

  const start = useCallback(async (target: UploadTarget) => {
    if (uploadIdRef.current) return;
    const uploadId = createClientMsgId();
    uploadIdRef.current = uploadId;
    setUpload({
      phase: 'picking',
      uploadId,
      target,
      local: null,
      sent: 0,
      total: 0,
      file: null,
      error: null,
      retryable: false,
    });
    try {
      const result = await desktop().files.pickUpload({ uploadId, target });
      if (!aliveRef.current || uploadIdRef.current !== uploadId) return;
      if (result.status === 'started') {
        setUpload(previous => {
          if (previous.uploadId !== uploadId) return previous;
          return {
            ...previous,
            phase: previous.phase === 'picking' ? 'uploading' : previous.phase,
            local: previous.local ?? result.local,
            total: previous.total || result.local.size,
          };
        });
        return;
      }
      if (result.status === 'cancelled') {
        uploadIdRef.current = null;
        setUpload(idleState());
        return;
      }
      uploadIdRef.current = null;
      setUpload({
        phase: 'failed',
        uploadId,
        target,
        local: null,
        sent: 0,
        total: 0,
        file: null,
        error: result.error,
        retryable: false,
      });
    } catch {
      if (!aliveRef.current || uploadIdRef.current !== uploadId) return;
      uploadIdRef.current = null;
      setUpload({
        phase: 'failed',
        uploadId,
        target,
        local: null,
        sent: 0,
        total: 0,
        file: null,
        error: { code: 'invalid_response', message: '文件请求失败。' },
        retryable: false,
      });
    }
  }, []);

  const retry = useCallback(async () => {
    const previous = uploadIdRef.current;
    const current = uploadRef.current;
    if (!previous || current.phase !== 'failed' || !current.retryable) return;
    const uploadId = createClientMsgId();
    uploadIdRef.current = uploadId;
    setUpload({
      ...current,
      phase: 'picking',
      uploadId,
      sent: 0,
      total: 0,
      file: null,
      error: null,
    });
    try {
      const result = await desktop().files.retryUpload({ uploadId, retryOf: previous });
      if (!aliveRef.current || uploadIdRef.current !== uploadId) return;
      if (result.status === 'started') {
        setUpload(prev => {
          if (prev.uploadId !== uploadId) return prev;
          return {
            ...prev,
            phase: prev.phase === 'picking' ? 'uploading' : prev.phase,
            local: prev.local ?? result.local,
            total: prev.total || result.local.size,
          };
        });
        return;
      }
      uploadIdRef.current = null;
      setUpload(prev => ({
        ...prev,
        phase: 'failed',
        error: result.error,
        retryable: false,
      }));
    } catch {
      if (!aliveRef.current || uploadIdRef.current !== uploadId) return;
      uploadIdRef.current = null;
      setUpload(prev => ({
        ...prev,
        phase: 'failed',
        error: { code: 'invalid_response', message: '文件请求失败。' },
        retryable: false,
      }));
    }
  }, []);

  const cancel = useCallback(() => {
    const uploadId = uploadIdRef.current;
    uploadIdRef.current = null;
    setUpload(idleState());
    if (uploadId) void desktop().files.cancelUpload(uploadId).catch(() => {});
  }, []);

  return { upload, start, retry, cancel };
}
