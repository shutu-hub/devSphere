import { useQuery } from '@tanstack/react-query';
import {
  desktop,
  type FileContext,
  type FileError,
  type FileMetadataItemResult,
  type FileView,
} from '../../shared/api/desktop';
import { chatKeys } from '../chat/query-keys';

export class FileRequestError extends Error {
  readonly error: FileError;
  constructor(error: FileError) {
    super(error.message);
    this.name = 'FileRequestError';
    this.error = error;
  }
}

type PendingMetadata = {
  fileId: string;
  context: FileContext;
  resolve: (view: FileView | null) => void;
  reject: (error: Error) => void;
};

const MAX_BATCH = 50;
const MAX_IN_FLIGHT = 2;
let queue: PendingMetadata[] = [];
let scheduled = false;
let inFlight = 0;
let batchEpoch = 0;

function cancelledError() {
  return new FileRequestError({ code: 'cancelled', message: '操作已取消。' });
}

export function clearFileMetadataBatcher() {
  batchEpoch += 1;
  const pending = queue;
  queue = [];
  for (const item of pending) item.reject(cancelledError());
}

function schedule() {
  if (scheduled || inFlight >= MAX_IN_FLIGHT || queue.length === 0) return;
  scheduled = true;
  setTimeout(() => {
    scheduled = false;
    flush();
  }, 0);
}

function flush() {
  if (inFlight >= MAX_IN_FLIGHT || queue.length === 0) return;
  const batch: PendingMetadata[] = [];
  const deferred: PendingMetadata[] = [];
  const seen = new Set<string>();
  for (const item of queue) {
    if (batch.length < MAX_BATCH && !seen.has(item.fileId)) {
      batch.push(item);
      seen.add(item.fileId);
    } else {
      deferred.push(item);
    }
  }
  queue = deferred;
  if (batch.length === 0) {
    if (queue.length > 0) schedule();
    return;
  }
  const epoch = batchEpoch;
  inFlight += 1;
  void desktop().files.readMetadata({
    items: batch.map(item => ({ fileId: item.fileId, context: item.context })),
  }).then(result => {
    if (epoch !== batchEpoch) {
      for (const item of batch) item.reject(cancelledError());
      return;
    }
    if (!result.ok) {
      for (const item of batch) item.reject(new FileRequestError(result.error));
      return;
    }
    const byId = new Map<string, FileMetadataItemResult>();
    for (const item of result.items) {
      if (!byId.has(item.fileId)) byId.set(item.fileId, item);
    }
    for (const item of batch) {
      const found = byId.get(item.fileId);
      item.resolve(found && found.status === 'ok' ? found.view : null);
    }
  }).catch(() => {
    const error = new FileRequestError({ code: 'invalid_response', message: '文件服务返回了非预期响应。' });
    for (const item of batch) item.reject(error);
  }).finally(() => {
    inFlight -= 1;
    schedule();
  });
  if (queue.length > 0) schedule();
}

function requestFileMetadata(fileId: string, context: FileContext): Promise<FileView | null> {
  return new Promise((resolve, reject) => {
    queue.push({ fileId, context, resolve, reject });
    schedule();
  });
}

const metadataQueryOptions = {
  retry: false,
  staleTime: Infinity,
  refetchOnWindowFocus: false,
  refetchOnReconnect: false,
} as const;

export function useFileMetadata(roomId: string, messageId: string, fileId: string, enabled = true) {
  return useQuery({
    queryKey: chatKeys.fileMessage(roomId, messageId, fileId),
    queryFn: () => requestFileMetadata(fileId, { kind: 'message', messageId }),
    enabled: Boolean(roomId && messageId && fileId) && enabled,
    ...metadataQueryOptions,
  });
}
