import { useEffect, useMemo, useState, type FormEvent } from 'react';
import {
  ArrowDown,
  ArrowUp,
  ImagePlus,
  LoaderCircle,
  Play,
  RotateCw,
  Trash2,
  Video as VideoIcon,
  Users,
} from 'lucide-react';
import { desktop } from '../../shared/api/desktop';
import type { MomentMediaKind, MomentVisibility } from '../../shared/api/moments-types';
import {
  charLength,
  isMomentVisibility,
  MOMENT_CONTENT_MAX,
  MOMENT_MEDIA_MAX,
  validateCreateMomentInput,
} from '../../shared/api/moments-validation';
import { createClientMsgId } from '../../shared/lib/random-id';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '../../shared/ui/dropdown-menu';
import { Label } from '../../shared/ui/label';
import { Progress } from '../../shared/ui/progress';
import { Textarea } from '../../shared/ui/textarea';
import { useContacts } from '../chat/queries';
import { FriendPicker } from '../contacts/friend-picker';
import { useFileImage } from '../files/use-file-image';
import { formatFileSize } from '../files/format';
import { useCreateMoment } from './queries';
import { useMomentsStore, type DraftMedia } from './store';
import { visibilityText } from './model';
import { MomentUserName } from './moments-user';
import { momentsErrorCode, momentsErrorText } from './format';

const VISIBILITY_OPTIONS: Array<{ value: MomentVisibility; label: string }> = [
  { value: 'friends', label: '朋友可见' },
  { value: 'private', label: '仅自己' },
  { value: 'selected', label: '部分可见' },
  { value: 'excluded', label: '不给谁看' },
];

function DraftMediaPreview({ media }: { media: DraftMedia }) {
  const image = useFileImage({
    fileId: media.status === 'ready' && media.kind === 'image' ? media.fileId : null,
    context: { kind: 'owned_upload', uploadId: media.uploadId },
    variant: 'thumbnail',
  });
  return (
    <div className="flex size-14 shrink-0 items-center justify-center overflow-hidden rounded-md border bg-muted">
      {media.kind === 'video' ? (
        <Play className="size-5 text-muted-foreground" aria-hidden="true" />
      ) : image.status === 'ready' ? (
        <img src={image.url} alt="" className="size-full object-cover" draggable={false} />
      ) : (
        <ImagePlus className="size-5 text-muted-foreground" aria-hidden="true" />
      )}
    </div>
  );
}

function DraftMediaRow({
  media,
  index,
  count,
  disabled,
  onMove,
  onCancel,
  onRetry,
}: {
  media: DraftMedia;
  index: number;
  count: number;
  disabled: boolean;
  onMove: (direction: -1 | 1) => void;
  onCancel: () => void;
  onRetry: () => void;
}) {
  const name = media.localName ?? (media.kind === 'video' ? '视频' : '图片');
  const active = media.status === 'picking' || media.status === 'uploading' || media.status === 'processing';
  const percent = media.total > 0 ? Math.round((Math.min(media.sent, media.total) / media.total) * 100) : 0;
  const statusText = media.status === 'picking'
    ? '选择中…'
    : media.status === 'uploading'
      ? `上传中 ${percent}%`
      : media.status === 'processing'
        ? '处理中…'
        : media.status === 'ready'
          ? '已上传'
          : '上传失败';
  return (
    <li className="flex items-start gap-2 rounded-md border p-2" data-draft-media={media.localId}>
      <DraftMediaPreview media={media} />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="min-w-0 flex-1 truncate text-sm">{name}</span>
          {media.localSize > 0 && (
            <span className="shrink-0 text-xs text-muted-foreground">{formatFileSize(media.localSize)}</span>
          )}
        </div>
        <div className="flex items-center gap-2 text-xs text-muted-foreground" aria-live="polite">
          <span>{statusText}</span>
          {media.status === 'failed' && media.error && (
            <span className="text-destructive" role="alert">{media.error.message}</span>
          )}
        </div>
        {active && <Progress value={percent} aria-label={`${name} 上传进度`} />}
        <div className="flex flex-wrap gap-1">
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={`上移${name}`}
            disabled={disabled || index === 0}
            onClick={() => onMove(-1)}
          >
            <ArrowUp aria-hidden="true" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={`下移${name}`}
            disabled={disabled || index === count - 1}
            onClick={() => onMove(1)}
          >
            <ArrowDown aria-hidden="true" />
          </Button>
          {media.status === 'failed' && media.retryable && (
            <Button
              type="button"
              variant="outline"
              className="h-11"
              disabled={disabled}
              aria-label={`重试上传${name}`}
              onClick={onRetry}
            >
              <RotateCw aria-hidden="true" />重试
            </Button>
          )}
          {media.status === 'failed' && !media.retryable && (
            <Button
              type="button"
              variant="outline"
              className="h-11"
              disabled={disabled}
              aria-label={`移除${name}`}
              onClick={onCancel}
            >
              <Trash2 aria-hidden="true" />移除
            </Button>
          )}
          {active && (
            <Button
              type="button"
              variant="outline"
              className="h-11"
              disabled={disabled || media.status === 'picking'}
              aria-label={`取消上传${name}`}
              onClick={onCancel}
            >
              取消上传
            </Button>
          )}
          {media.status === 'ready' && (
            <Button
              type="button"
              variant="outline"
              className="h-11"
              disabled={disabled}
              aria-label={`移除${name}`}
              onClick={onCancel}
            >
              <Trash2 aria-hidden="true" />移除
            </Button>
          )}
        </div>
      </div>
    </li>
  );
}

export function MomentComposer({
  user,
  open,
  onOpenChange,
}: {
  user: { id: string };
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const draft = useMomentsStore(state => state.draft);
  const setText = useMomentsStore(state => state.setText);
  const setVisibility = useMomentsStore(state => state.setVisibility);
  const setTargetIds = useMomentsStore(state => state.setTargetIds);
  const removeMedia = useMomentsStore(state => state.removeMedia);
  const moveMedia = useMomentsStore(state => state.moveMedia);
  const resetClientMomentId = useMomentsStore(state => state.resetClientMomentId);
  const clearDraft = useMomentsStore(state => state.clearDraft);
  const createMoment = useCreateMoment(user.id);
  const contacts = useContacts();
  const [pickerOpen, setPickerOpen] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [localError, setLocalError] = useState('');

  const friendContacts = useMemo(
    () => (contacts.data ?? []).filter(contact => contact.user_id !== user.id),
    [contacts.data, user.id],
  );
  const friendIds = useMemo(
    () => new Set(friendContacts.map(contact => contact.user_id)),
    [friendContacts],
  );

  useEffect(() => {
    if (!open) return;
    return desktop().files.onUpload(event => {
      const state = useMomentsStore.getState();
      const media = state.draft.media.find(item => item.uploadId === event.uploadId);
      if (!media) return;
      if (event.type === 'progress') {
        const total = event.total > 0 ? event.total : media.total;
        const sent = Math.max(0, Math.min(event.sent, total > 0 ? total : event.sent));
        state.updateMedia(media.localId, {
          status: total > 0 && sent >= total ? 'processing' : 'uploading',
          sent,
          total,
        });
        return;
      }
      if (event.type === 'ready') {
        state.updateMedia(media.localId, {
          status: 'ready',
          fileId: event.file.id,
          localName: event.file.name,
          localSize: event.file.size,
          sent: event.file.size,
          total: event.file.size,
          error: null,
          retryable: false,
        });
        return;
      }
      if (event.type === 'failed') {
        state.updateMedia(media.localId, {
          status: 'failed',
          error: event.error,
          retryable: event.retryable,
        });
        return;
      }
      if (event.type === 'cancelled') removeMedia(media.localId);
    });
  }, [open, removeMedia]);

  // Leaving the moments workspace cancels in-flight uploads owned by Main and
  // clears the local draft, so no upload/timer/listener outlives the page.
  useEffect(() => () => {
    const store = useMomentsStore.getState();
    for (const media of store.draft.media) {
      void desktop().files.cancelUpload(media.uploadId).catch(() => {});
    }
    store.clearDraft();
  }, []);

  const readyMedia = draft.media.filter(item => item.status === 'ready' && item.fileId !== null);
  const allReady = draft.media.every(item => item.status === 'ready' && item.fileId !== null);
  const images = draft.media.filter(item => item.kind === 'image').length;
  const videos = draft.media.filter(item => item.kind === 'video').length;
  const textLength = charLength(draft.text);
  const input = {
    client_moment_id: draft.clientMomentId,
    content: draft.text,
    media: readyMedia.map(item => ({ file_id: item.fileId!, kind: item.kind })),
    visibility: draft.visibility,
    ...(draft.visibility === 'selected' || draft.visibility === 'excluded'
      ? { target_user_ids: draft.targetIds }
      : {}),
  };
  const validation = validateCreateMomentInput(input);
  const busy = createMoment.isPending;
  const hasContent = draft.text.length > 0 || draft.media.length > 0;
  const canPublish = !busy && allReady && validation.ok;
  const publishHint = !allReady
    ? (draft.media.some(item => item.status === 'failed')
      ? '请移除或重试未完成的媒体。'
      : '请等待上传完成后再发布。')
    : validation.ok
      ? ''
      : validation.message;

  function cancelAllUploads() {
    for (const media of useMomentsStore.getState().draft.media) {
      void desktop().files.cancelUpload(media.uploadId).catch(() => {});
    }
  }

  function requestClose() {
    if (busy) return;
    if (hasContent) {
      setConfirmDiscard(true);
      return;
    }
    setLocalError('');
    createMoment.reset();
    setPickerOpen(false);
    onOpenChange(false);
  }

  function discardAndClose() {
    cancelAllUploads();
    clearDraft();
    createMoment.reset();
    setLocalError('');
    setConfirmDiscard(false);
    setPickerOpen(false);
    onOpenChange(false);
  }

  async function startPick(kind: MomentMediaKind) {
    const state = useMomentsStore.getState();
    const currentMedia = state.draft.media;
    const currentImages = currentMedia.filter(item => item.kind === 'image').length;
    const currentVideos = currentMedia.filter(item => item.kind === 'video').length;
    if (kind === 'video' && currentMedia.length > 0) return;
    if (kind === 'image' && (currentVideos > 0 || currentImages >= MOMENT_MEDIA_MAX)) return;
    const uploadId = createClientMsgId();
    const localId = createClientMsgId();
    state.addMedia({
      localId,
      kind,
      uploadId,
      status: 'picking',
      localName: null,
      localSize: 0,
      sent: 0,
      total: 0,
      fileId: null,
      error: null,
      retryable: false,
    });
    setLocalError('');
    try {
      const result = await desktop().files.pickUpload({
        uploadId,
        target: kind === 'image' ? 'moment_image' : 'moment_video',
      });
      const latest = useMomentsStore.getState();
      const current = latest.draft.media.find(item => item.localId === localId);
      if (!current) {
        if (result.status === 'started') {
          void desktop().files.cancelUpload(uploadId).catch(() => {});
        }
        return;
      }
      if (result.status === 'started') {
        latest.updateMedia(localId, {
          ...(current.status === 'picking' ? { status: 'uploading' as const } : {}),
          localName: current.localName ?? result.local.name,
          localSize: current.localSize || result.local.size,
          total: current.total || result.local.size,
        });
      } else if (result.status === 'cancelled') {
        latest.removeMedia(localId);
      } else {
        latest.updateMedia(localId, {
          status: 'failed',
          error: result.error,
          retryable: false,
        });
      }
    } catch {
      const latest = useMomentsStore.getState();
      if (latest.draft.media.some(item => item.localId === localId)) {
        latest.updateMedia(localId, {
          status: 'failed',
          error: { code: 'invalid_response', message: '文件请求失败。' },
          retryable: false,
        });
      }
    }
  }

  async function retryMedia(media: DraftMedia) {
    if (media.status !== 'failed' || !media.retryable) return;
    const newUploadId = createClientMsgId();
    const previousUploadId = media.uploadId;
    useMomentsStore.getState().updateMedia(media.localId, {
      uploadId: newUploadId,
      status: 'picking',
      error: null,
      retryable: false,
      sent: 0,
      total: 0,
      fileId: null,
    });
    try {
      const result = await desktop().files.retryUpload({
        uploadId: newUploadId,
        retryOf: previousUploadId,
      });
      const latest = useMomentsStore.getState();
      const current = latest.draft.media.find(item => item.localId === media.localId);
      if (!current) return;
      if (result.status === 'started') {
        latest.updateMedia(media.localId, {
          ...(current.status === 'picking' ? { status: 'uploading' as const } : {}),
          localName: current.localName ?? result.local.name,
          localSize: current.localSize || result.local.size,
          total: current.total || result.local.size,
        });
      } else {
        latest.updateMedia(media.localId, {
          status: 'failed',
          error: result.error,
          retryable: false,
        });
      }
    } catch {
      const latest = useMomentsStore.getState();
      if (latest.draft.media.some(item => item.localId === media.localId)) {
        latest.updateMedia(media.localId, {
          status: 'failed',
          error: { code: 'invalid_response', message: '文件请求失败。' },
          retryable: false,
        });
      }
    }
  }

  function cancelMedia(media: DraftMedia) {
    removeMedia(media.localId);
    void desktop().files.cancelUpload(media.uploadId).catch(() => {});
  }

  function openFriendPicker() {
    if (contacts.data) {
      const valid = draft.targetIds.filter(id => id !== user.id && friendIds.has(id));
      if (valid.length !== draft.targetIds.length) setTargetIds(valid);
    }
    setPickerOpen(true);
  }

  function toggleTarget(userId: string) {
    if (userId === user.id || !friendIds.has(userId)) return;
    if (draft.targetIds.includes(userId)) {
      setTargetIds(draft.targetIds.filter(id => id !== userId));
    } else if (draft.targetIds.length < 1000) {
      setTargetIds([...draft.targetIds, userId]);
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !allReady || !validation.ok) {
      setLocalError(publishHint || '请检查发布内容。');
      return;
    }
    setLocalError('');
    createMoment.mutate(input, {
      onSuccess: () => {
        cancelAllUploads();
        clearDraft();
        setLocalError('');
        setPickerOpen(false);
        onOpenChange(false);
      },
    });
  }

  const audience = draft.visibility === 'selected' || draft.visibility === 'excluded';
  const canAddImage = videos === 0 && images < MOMENT_MEDIA_MAX && !busy;
  const canAddVideo = draft.media.length === 0 && !busy;
  const errorCode = momentsErrorCode(createMoment.error);

  return (
    <>
    <Dialog open={open} onOpenChange={value => { if (value) onOpenChange(true); else requestClose(); }}>
      <DialogContent className="max-h-[90vh] w-[calc(100vw-2rem)] max-w-xl overflow-y-auto" closeLabel="关闭发布器">
        <DialogHeader>
          <DialogTitle>发布朋友圈</DialogTitle>
          <DialogDescription className="sr-only">填写文字、添加图片或视频并选择可见范围</DialogDescription>
        </DialogHeader>
        <form className="flex flex-col gap-4" onSubmit={submit} noValidate>
          <div className="flex flex-col gap-2">
            <Label htmlFor="moment-content">文字</Label>
            <Textarea
              id="moment-content"
              value={draft.text}
              disabled={busy}
              placeholder="这一刻的想法…"
              className="min-h-24"
              aria-describedby="moment-content-hint"
              onChange={event => {
                setText(Array.from(event.target.value).slice(0, MOMENT_CONTENT_MAX).join(''));
                if (localError) setLocalError('');
              }}
            />
            <p id="moment-content-hint" className="text-xs text-muted-foreground">
              还可输入 {Math.max(0, MOMENT_CONTENT_MAX - textLength)} 字
            </p>
          </div>
          <div className="flex flex-col gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={!canAddImage}
                onClick={() => void startPick('image')}
              >
                <ImagePlus aria-hidden="true" />添加图片
              </Button>
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={!canAddVideo}
                onClick={() => void startPick('video')}
              >
                <VideoIcon aria-hidden="true" />添加视频
              </Button>
              <span className="text-xs text-muted-foreground">最多 9 张图片或 1 个视频，不可混合</span>
            </div>
            {draft.media.length > 0 && (
              <ul className="flex flex-col gap-2" aria-label="待发布的媒体">
                {draft.media.map((media, index) => (
                  <DraftMediaRow
                    key={media.localId}
                    media={media}
                    index={index}
                    count={draft.media.length}
                    disabled={busy}
                    onMove={direction => moveMedia(media.localId, direction)}
                    onCancel={() => cancelMedia(media)}
                    onRetry={() => void retryMedia(media)}
                  />
                ))}
              </ul>
            )}
          </div>
          <div className="flex flex-col gap-2">
            <Label id="moment-visibility-label">可见范围</Label>
            <div className="flex flex-wrap items-center gap-2">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    type="button"
                    variant="outline"
                    className="h-11"
                    disabled={busy}
                    aria-describedby="moment-visibility-label"
                  >
                    可见范围：{visibilityText(draft.visibility)}
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuRadioGroup
                    value={draft.visibility}
                    onValueChange={value => {
                      if (!isMomentVisibility(value)) return;
                      setVisibility(value);
                      if (value === 'selected' || value === 'excluded') openFriendPicker();
                    }}
                  >
                    {VISIBILITY_OPTIONS.map(option => (
                      <DropdownMenuRadioItem key={option.value} value={option.value}>
                        {option.label}
                      </DropdownMenuRadioItem>
                    ))}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
              {audience && (
                <>
                  <Button
                    type="button"
                    variant="outline"
                    className="h-11"
                    disabled={busy}
                    onClick={openFriendPicker}
                  >
                    <Users aria-hidden="true" />选择好友（已选 {draft.targetIds.length}）
                  </Button>
                  {draft.targetIds.length > 0 && (
                    <Button
                      type="button"
                      variant="ghost"
                      className="h-11"
                      disabled={busy}
                      onClick={() => setTargetIds([])}
                    >
                      清空
                    </Button>
                  )}
                </>
              )}
            </div>
          </div>
          {publishHint && (
            <p className="text-sm text-muted-foreground" role="status">{publishHint}</p>
          )}
          {(localError || createMoment.isError) && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>无法发布</AlertTitle>
              <AlertDescription className="flex flex-col items-start gap-2">
                {localError || momentsErrorText(createMoment.error)}
                {(errorCode === 'moment_conflict' || errorCode === 'moment_deleted') && (
                  <Button
                    type="button"
                    variant="outline"
                    className="h-11"
                    disabled={busy}
                    onClick={() => { resetClientMomentId(); createMoment.reset(); setLocalError(''); }}
                  >
                    重新编辑
                  </Button>
                )}
              </AlertDescription>
            </Alert>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" className="h-11" disabled={busy} onClick={requestClose}>
              取消
            </Button>
            <Button type="submit" className="h-11" disabled={!canPublish} aria-busy={busy}>
              {busy && <LoaderCircle className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
              {busy ? '发布中…' : '发布'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
    <ConfirmDialog
      open={confirmDiscard}
      onOpenChange={value => { if (!busy) setConfirmDiscard(value); }}
      title="放弃发布"
      description="放弃后本次填写的文字、媒体和上传内容不会保留。"
      confirmLabel="放弃"
      destructive
      onConfirm={discardAndClose}
    />
    <Dialog open={pickerOpen} onOpenChange={setPickerOpen}>
          <DialogContent className="max-h-[85vh] w-[calc(100vw-2rem)] max-w-lg overflow-y-auto" closeLabel="关闭好友选择">
            <DialogHeader>
              <DialogTitle>选择好友</DialogTitle>
              <DialogDescription>
                {draft.visibility === 'selected' ? '仅所选好友可见。' : '所选好友不可见。'}
              </DialogDescription>
            </DialogHeader>
            {contacts.isPending && (
              <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
                <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                正在加载好友…
              </p>
            )}
            {contacts.isError && (
              <Alert variant="destructive" role="alert">
                <AlertTitle>好友列表不可用</AlertTitle>
                <AlertDescription className="flex flex-col items-start gap-2">
                  无法读取好友，请稍后重试。
                  <Button type="button" variant="outline" className="h-11" onClick={() => void contacts.refetch()}>
                    重试
                  </Button>
                </AlertDescription>
              </Alert>
            )}
            {contacts.isSuccess && friendContacts.length === 0 && (
              <p className="text-sm text-muted-foreground">暂无好友。</p>
            )}
            {contacts.isSuccess && friendContacts.length > 0 && (
              <>
                {draft.targetIds.length > 0 && (
                  <div className="flex max-h-32 flex-col gap-1 overflow-y-auto rounded-md border p-2" role="list" aria-label="已选好友">
                    {draft.targetIds.map(id => (
                      <div key={id} className="flex items-center justify-between gap-2 text-sm" role="listitem">
                        <MomentUserName userId={id} />
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          aria-label="移除已选好友"
                          onClick={() => toggleTarget(id)}
                        >
                          移除
                        </Button>
                      </div>
                    ))}
                  </div>
                )}
                <FriendPicker
                  contacts={friendContacts}
                  selectedIds={draft.targetIds}
                  onSelect={toggleTarget}
                  ariaLabel="选择可见好友"
                />
              </>
            )}
            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                className="h-11"
                disabled={draft.targetIds.length === 0}
                onClick={() => setTargetIds([])}
              >
                清空
              </Button>
              <Button
                type="button"
                className="h-11"
                onClick={() => {
                  if (contacts.data) {
                    setTargetIds(draft.targetIds.filter(id => id !== user.id && friendIds.has(id)));
                  }
                  setPickerOpen(false);
                }}
              >
                完成
              </Button>
            </DialogFooter>
          </DialogContent>
    </Dialog>
    </>
  );
}
