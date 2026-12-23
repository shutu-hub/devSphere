import { useEffect, useRef, useState } from 'react';
import { ImagePlus, LoaderCircle, Trash2 } from 'lucide-react';
import { ChatApiError } from '../../shared/api/chat';
import type { RoomSummary } from '../../shared/api/chat-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Progress } from '../../shared/ui/progress';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { RoomAvatar } from '../files/room-avatar';
import { useFileUpload } from '../files/use-file-upload';
import { formatFileSize } from '../files/format';
import { errorText } from '../chat/format';
import { chatSession } from '../chat/session-runtime';
import { useChatStore } from '../chat/chat-store';
import { isProtocolBlocked } from '../chat/model/connection';
import { isSafeImageMime } from '../../shared/lib/file-content';

const OVERRIDES = {
  profile_version_conflict: '群资料已更新，请刷新后重试。',
  forbidden: '没有权限执行此操作。',
  file_unavailable: '文件不可用。',
  dependency_unavailable: '服务暂时不可用，请稍后重试。',
};

export function GroupAvatarSection({
  room,
  canEdit,
  onRefresh,
  idPrefix = '',
}: {
  room: RoomSummary;
  canEdit: boolean;
  onRefresh?: () => Promise<void> | void;
  idPrefix?: string;
}) {
  const { upload, start, retry, cancel } = useFileUpload();
  const [binding, setBinding] = useState(false);
  const [localError, setLocalError] = useState('');
  const [status, setStatus] = useState('');
  const [removeOpen, setRemoveOpen] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState('');
  const protocolBlocked = useChatStore(state => isProtocolBlocked(state.connection));
  const appliedUploadRef = useRef<string | null>(null);
  const roomRef = useRef(room);
  const refreshRef = useRef(onRefresh);

  useEffect(() => {
    roomRef.current = room;
  }, [room]);

  useEffect(() => {
    refreshRef.current = onRefresh;
  }, [onRefresh]);

  useEffect(() => {
    if (upload.phase !== 'ready' || upload.target !== 'room_avatar' || !upload.file || !upload.uploadId) return;
    if (!isSafeImageMime(upload.file.content_type)) return;
    if (appliedUploadRef.current === upload.uploadId) return;
    appliedUploadRef.current = upload.uploadId;
    const fileId = upload.file.id;
    let cancelled = false;
    setBinding(true);
    setLocalError('');
    setStatus('');
    void chatSession.updateRoomProfile(roomRef.current.id, {
      expectedProfileVersion: roomRef.current.profile_version,
      avatarFileId: fileId,
    }).then(() => {
      if (cancelled) return;
      setBinding(false);
      setStatus('群头像已更新。');
      cancel();
      void refreshRef.current?.();
    }).catch(caught => {
      if (cancelled) return;
      setBinding(false);
      setStatus('');
      setLocalError(errorText(caught, OVERRIDES));
      cancel();
      if (caught instanceof ChatApiError && (caught.status === 403 || caught.status === 409)) {
        void refreshRef.current?.();
      }
    });
    return () => { cancelled = true; };
  }, [cancel, upload.file, upload.phase, upload.target, upload.uploadId]);

  function beginSelect() {
    setLocalError('');
    setStatus('');
    void start('room_avatar');
  }

  async function removeAvatar() {
    if (removing || protocolBlocked) return;
    setRemoving(true);
    setRemoveError('');
    try {
      await chatSession.updateRoomProfile(roomRef.current.id, {
        expectedProfileVersion: roomRef.current.profile_version,
        avatarFileId: null,
      });
      setRemoveOpen(false);
      setLocalError('');
      setStatus('群头像已移除。');
      void refreshRef.current?.();
    } catch (caught) {
      setRemoveError(errorText(caught, OVERRIDES));
      if (caught instanceof ChatApiError && (caught.status === 403 || caught.status === 409)) {
        void refreshRef.current?.();
      }
    } finally {
      setRemoving(false);
    }
  }

  const active = upload.phase === 'picking' || upload.phase === 'uploading' ||
    upload.phase === 'processing' || upload.phase === 'ready' || binding;
  const busy = active || removing || protocolBlocked;
  const invalidAvatar = upload.phase === 'ready' && upload.target === 'room_avatar' &&
    Boolean(upload.file) && !isSafeImageMime(upload.file?.content_type ?? '');
  const percent = upload.total > 0 ? Math.min(100, Math.round((upload.sent / upload.total) * 100)) : 0;

  return (
    <section className="flex flex-col gap-3" aria-labelledby={`${idPrefix}group-avatar-title`}>
      <div className="flex items-center gap-4">
        <RoomAvatar room={room} className="size-16 shrink-0" imageClassName="object-cover" />
        <div className="flex min-w-0 flex-1 flex-col gap-2">
          <h3 id={`${idPrefix}group-avatar-title`} className="text-sm font-semibold">群头像</h3>
          {canEdit ? (
            <div className="flex flex-wrap gap-2">
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={busy}
                aria-busy={binding}
                onClick={beginSelect}
              >
                {room.avatar_file_id ? '更换头像' : '设置头像'}
                <ImagePlus aria-hidden="true" />
              </Button>
              {room.avatar_file_id && (
                <Button
                  type="button"
                  variant="outline"
                  className="h-11"
                  disabled={busy}
                  onClick={() => { setRemoveError(''); setRemoveOpen(true); }}
                >
                  移除头像
                  <Trash2 aria-hidden="true" />
                </Button>
              )}
            </div>
          ) : (
            <p className="text-xs text-muted-foreground">仅群主和管理员可以修改群头像。</p>
          )}
        </div>
      </div>
      {upload.phase === 'picking' && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在选择图片…
        </p>
      )}
      {(upload.phase === 'uploading' || upload.phase === 'processing') && upload.local && (
        <div className="flex flex-col gap-2">
          <p className="text-sm text-muted-foreground" role="status">
            {upload.local.name} · {formatFileSize(upload.local.size)}
          </p>
          <Progress
            value={upload.phase === 'processing' ? 100 : percent}
            aria-label="上传进度"
          />
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-xs text-muted-foreground" role="status">
              {upload.phase === 'processing'
                ? '处理中…'
                : `上传中 ${percent}% · ${formatFileSize(upload.sent)} / ${formatFileSize(upload.total)}`}
            </span>
            <Button type="button" variant="outline" className="h-11" onClick={cancel}>取消上传</Button>
          </div>
        </div>
      )}
      {binding && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在更新头像…
        </p>
      )}
      {invalidAvatar && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>无法更新群头像</AlertTitle>
          <AlertDescription className="flex flex-wrap items-center gap-2">
            所选文件不是可用图片。
            <Button
              type="button"
              variant="outline"
              className="h-11"
              onClick={() => { cancel(); setLocalError(''); setStatus(''); void start('room_avatar'); }}
            >
              重新选择
            </Button>
            <Button type="button" variant="ghost" className="h-11" onClick={cancel}>移除</Button>
          </AlertDescription>
        </Alert>
      )}
      {upload.phase === 'failed' && upload.error && !binding && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>群头像上传失败</AlertTitle>
          <AlertDescription className="flex flex-wrap items-center gap-2">
            {upload.error.message}
            {upload.retryable && (
              <Button type="button" variant="outline" className="h-11" onClick={() => void retry()}>
                重试
              </Button>
            )}
            {!upload.retryable && (
              <Button
                type="button"
                variant="outline"
                className="h-11"
                onClick={() => { cancel(); setLocalError(''); setStatus(''); void start('room_avatar'); }}
              >
                重新选择
              </Button>
            )}
            <Button type="button" variant="ghost" className="h-11" onClick={cancel}>移除</Button>
          </AlertDescription>
        </Alert>
      )}
      {localError && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>无法更新群头像</AlertTitle>
          <AlertDescription>{localError}</AlertDescription>
        </Alert>
      )}
      {status && <p role="status" className="text-sm text-muted-foreground">{status}</p>}
      <ConfirmDialog
        open={removeOpen}
        onOpenChange={value => { if (!removing) setRemoveOpen(value); }}
        title="移除群头像"
        description="移除后，所有成员都会看到默认群头像；该操作不会删除文件。"
        confirmLabel="移除头像"
        destructive
        pending={removing}
        error={removeError}
        onConfirm={() => void removeAvatar()}
      />
    </section>
  );
}
