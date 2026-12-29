import { useEffect, useRef, useState } from 'react';
import { Camera, ImageOff, LoaderCircle, Trash2 } from 'lucide-react';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { Progress } from '../../shared/ui/progress';
import type { AuthUser } from '../../shared/api/desktop';
import { cn } from '../../shared/lib/utils';
import { UserAvatar } from '@/shared/components/user-avatar';
import { useFileImage } from '../files/use-file-image';
import { useFileUpload } from '../files/use-file-upload';
import { formatFileSize } from '../files/format';
import { useClearCover, useSetCover, useUserCover } from './queries';
import { momentsErrorText } from './format';

function CoverImage({
  fileId,
  userId,
  className,
}: {
  fileId: string;
  userId: string;
  className?: string;
}) {
  const image = useFileImage({
    fileId,
    context: { kind: 'moment_cover', userId },
    variant: 'original',
  });
  return (
    <div className={cn('relative h-36 w-full overflow-hidden rounded-lg border bg-muted sm:h-44', className)}>
      {image.status === 'ready' && (
        <img src={image.url} alt="朋友圈封面" className="size-full object-cover" draggable={false} />
      )}
      {image.status === 'loading' && (
        <div className="flex size-full items-center justify-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载封面…
        </div>
      )}
      {image.status === 'error' && (
        <div className="flex size-full flex-col items-center justify-center gap-2 p-4 text-center text-sm text-muted-foreground" role="alert">
          <ImageOff className="size-5" aria-hidden="true" />
          <span>封面暂不可用</span>
          <Button type="button" variant="outline" className="h-11" onClick={image.retry}>
            重试
          </Button>
        </div>
      )}
    </div>
  );
}

export function MomentFeedCover({ user, onOpenProfile }: { user: AuthUser; onOpenProfile: () => void }) {
  const cover = useUserCover(user.id);
  const coverFileId = cover.data?.cover_file_id;
  return (
    <section aria-label="我的朋友圈封面">
      <div className="flex h-44 items-center justify-center bg-muted sm:h-55">
        {cover.isPending && <span className="text-sm text-muted-foreground" role="status">正在加载封面…</span>}
        {cover.isError && (
          <div className="flex flex-wrap items-center justify-center gap-2 px-2 text-sm text-muted-foreground" role="alert">
            <span>封面加载失败</span>
            <Button variant="outline" onClick={() => void cover.refetch()}>重试</Button>
          </div>
        )}
        {cover.isSuccess && (coverFileId
          ? <CoverImage fileId={coverFileId} userId={user.id} className="h-full rounded-none border-0 sm:h-full" />
          : <Button variant="outline" onClick={onOpenProfile}><Camera aria-hidden="true" />设置封面</Button>)}
      </div>
      <div className="pointer-events-none relative -mt-12 flex justify-end px-4 pb-4 sm:px-6">
        <Button
          variant="outline"
          aria-label="我的朋友圈"
          className="pointer-events-auto h-auto max-w-full justify-end gap-3 rounded-lg bg-background py-1 pr-1 pl-3"
          onClick={onOpenProfile}
        >
          <span className="min-w-0 truncate text-base">{user.display_name || user.username}</span>
          <UserAvatar profile={user} className="size-12 shrink-0 rounded-md sm:size-14" />
        </Button>
      </div>
    </section>
  );
}

export function MomentCoverBanner({
  userId,
  isSelf,
}: {
  userId: string;
  isSelf: boolean;
}) {
  const cover = useUserCover(userId);
  const setCover = useSetCover(userId);
  const clearCover = useClearCover(userId);
  const upload = useFileUpload();
  const submittedFileRef = useRef<string | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearError, setClearError] = useState('');
  const [uploadError, setUploadError] = useState('');

  // Once Main reports the upload ready, submit the real file id to Social.
  // Each uploaded file is submitted at most once; explicit retry reuses it.
  useEffect(() => {
    if (upload.upload.phase !== 'ready' || !upload.upload.file) return;
    const fileId = upload.upload.file.id;
    if (submittedFileRef.current === fileId) return;
    submittedFileRef.current = fileId;
    setUploadError('');
    setCover.mutate(fileId, {
      onSuccess: () => {
        upload.cancel();
        setCover.reset();
      },
      onError: error => {
        setUploadError(momentsErrorText(error));
      },
    });
  }, [setCover, upload]);

  async function startCoverPick() {
    if (upload.upload.phase === 'picking' || upload.upload.phase === 'uploading' ||
        upload.upload.phase === 'processing' || setCover.isPending) return;
    submittedFileRef.current = null;
    setUploadError('');
    setCover.reset();
    await upload.start('moment_cover');
  }

  function retrySaveCover() {
    if (!upload.upload.file || setCover.isPending) return;
    const fileId = upload.upload.file.id;
    setUploadError('');
    setCover.mutate(fileId, {
      onSuccess: () => {
        upload.cancel();
        setCover.reset();
      },
      onError: error => setUploadError(momentsErrorText(error)),
    });
  }

  async function confirmClearCover() {
    if (clearCover.isPending) return;
    setClearError('');
    try {
      await clearCover.mutateAsync();
      setConfirmClear(false);
    } catch (error) {
      setClearError(momentsErrorText(error));
    }
  }

  const uploadActive = upload.upload.phase === 'picking' || upload.upload.phase === 'uploading' ||
    upload.upload.phase === 'processing';
  const coverFileId = cover.data?.cover_file_id ?? null;

  return (
    <section className="flex flex-col gap-2" aria-label="朋友圈封面">
      {cover.isPending && (
        <div className="flex h-36 items-center justify-center gap-2 rounded-lg border bg-muted text-sm text-muted-foreground sm:h-44" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载封面…
        </div>
      )}
      {cover.isError && (
        <div className="flex h-36 flex-col items-center justify-center gap-2 rounded-lg border bg-muted p-4 text-center text-sm text-muted-foreground sm:h-44" role="alert">
          <ImageOff className="size-5" aria-hidden="true" />
          <span>封面加载失败</span>
          <Button type="button" variant="outline" className="h-11" onClick={() => void cover.refetch()}>
            重试
          </Button>
        </div>
      )}
      {cover.isSuccess && coverFileId && <CoverImage fileId={coverFileId} userId={userId} />}
      {cover.isSuccess && !coverFileId && (
        <div className="flex h-36 flex-col items-center justify-center gap-1 rounded-lg border bg-muted text-sm text-muted-foreground sm:h-44">
          <ImageOff className="size-5" aria-hidden="true" />
          <span>还没有封面</span>
        </div>
      )}
      {isSelf && (
        <div className="flex flex-col gap-2">
          {upload.upload.phase !== 'idle' && (
            <div className="flex flex-col gap-1 rounded-md border p-2 text-sm" aria-live="polite">
              <div className="flex items-center justify-between gap-2">
                <span className="min-w-0 truncate">
                  {upload.upload.local ? upload.upload.local.name : '选择封面图片…'}
                </span>
                {upload.upload.local && (
                  <span className="shrink-0 text-xs text-muted-foreground">
                    {formatFileSize(upload.upload.local.size)}
                  </span>
                )}
              </div>
              {(upload.upload.phase === 'picking' || upload.upload.phase === 'uploading' ||
                upload.upload.phase === 'processing') && (
                <Progress
                  value={upload.upload.total > 0
                    ? Math.round((upload.upload.sent / upload.upload.total) * 100)
                    : 0}
                  aria-label="封面上传进度"
                />
              )}
              {upload.upload.phase === 'failed' && upload.upload.error && (
                <p className="text-destructive" role="alert">{upload.upload.error.message}</p>
              )}
              {upload.upload.phase === 'ready' && setCover.isPending && (
                <p role="status">正在保存封面…</p>
              )}
              {upload.upload.phase === 'ready' && uploadError && (
                <div className="flex flex-col items-start gap-2">
                  <p className="text-destructive" role="alert">{uploadError}</p>
                  <div className="flex flex-wrap gap-2">
                    <Button type="button" variant="outline" className="h-11" onClick={retrySaveCover}>
                      重试保存
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      className="h-11"
                      onClick={() => {
                        upload.cancel();
                        setUploadError('');
                        submittedFileRef.current = null;
                        setCover.reset();
                      }}
                    >
                      更换图片
                    </Button>
                  </div>
                </div>
              )}
              <div className="flex flex-wrap gap-2">
                {uploadActive && (
                  <Button type="button" variant="outline" className="h-11" onClick={upload.cancel}>
                    取消上传
                  </Button>
                )}
                {upload.upload.phase === 'failed' && upload.upload.retryable && (
                  <Button type="button" variant="outline" className="h-11" onClick={() => void upload.retry()}>
                    重试上传
                  </Button>
                )}
                {upload.upload.phase === 'failed' && !upload.upload.retryable && (
                  <Button type="button" variant="outline" className="h-11" onClick={upload.cancel}>
                    移除
                  </Button>
                )}
              </div>
            </div>
          )}
          {setCover.isError && !uploadError && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>无法保存封面</AlertTitle>
              <AlertDescription>{momentsErrorText(setCover.error)}</AlertDescription>
            </Alert>
          )}
          {clearCover.isError && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>无法清除封面</AlertTitle>
              <AlertDescription>{momentsErrorText(clearCover.error)}</AlertDescription>
            </Alert>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="outline"
              className="h-11"
              disabled={uploadActive || setCover.isPending || upload.upload.phase === 'ready'}
              onClick={() => void startCoverPick()}
            >
              <Camera aria-hidden="true" />更换封面
            </Button>
            {coverFileId && (
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={clearCover.isPending || uploadActive || setCover.isPending}
                onClick={() => { setClearError(''); setConfirmClear(true); }}
              >
                <Trash2 aria-hidden="true" />清除封面
              </Button>
            )}
            {upload.upload.phase === 'ready' && !setCover.isPending && !uploadError && (
              <span className="text-sm text-muted-foreground" role="status">封面上传完成。</span>
            )}
          </div>
        </div>
      )}
      <ConfirmDialog
        open={confirmClear}
        onOpenChange={value => { if (!clearCover.isPending) setConfirmClear(value); }}
        title="清除封面"
        description="清除后好友将看不到你的朋友圈封面。"
        confirmLabel="清除封面"
        destructive
        pending={clearCover.isPending}
        error={clearError}
        onConfirm={() => void confirmClearCover()}
      />
    </section>
  );
}
