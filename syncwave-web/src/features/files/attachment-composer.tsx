import { useState } from 'react';
import { FileText, Image as ImageIcon, LoaderCircle, Paperclip, Sticker } from 'lucide-react';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Popover, PopoverContent, PopoverTrigger } from '../../shared/ui/popover';
import { Progress } from '../../shared/ui/progress';
import type { FileView, UploadTarget } from '../../shared/api/desktop';
import { canonicalFileContent, isSafeImageMime, type FileMessageContentType } from '../../shared/lib/file-content';
import { chatSession } from '../chat/session-runtime';
import { errorText } from '../chat/format';
import { useFileUpload } from './use-file-upload';
import { useFileImage } from './use-file-image';
import { formatFileSize } from './format';
import { recordRecentSticker } from '../stickers/recent-store';

const TARGET_LABEL: Record<
  Exclude<UploadTarget, 'room_avatar' | 'moment_image' | 'moment_video' | 'moment_cover'>,
  string
> = {
  image: '图片',
  file: '文件',
  sticker: '表情',
};
const INVALID_IMAGE_MESSAGE = '所选文件不是可用图片。';

function contentTypeFor(target: UploadTarget): FileMessageContentType {
  if (target === 'sticker') return 'sticker';
  if (target === 'image') return 'image';
  return 'file';
}

function OwnedUploadPreview({ file, uploadId }: { file: FileView; uploadId: string }) {
  const image = useFileImage({
    fileId: file.id,
    context: { kind: 'owned_upload', uploadId },
    variant: file.has_thumbnail ? 'thumbnail' : 'original',
    enabled: isSafeImageMime(file.content_type),
  });
  return (
    <div className="flex size-12 shrink-0 items-center justify-center overflow-hidden rounded-md bg-muted">
      {image.status === 'ready' ? (
        <img
          src={image.url}
          alt=""
          className="size-full object-cover"
          draggable={false}
        />
      ) : (
        <ImageIcon className="size-5 text-muted-foreground" aria-hidden="true" />
      )}
    </div>
  );
}

export function AttachmentComposer({
  roomId,
  accountId,
  disabled,
}: {
  roomId: string;
  accountId: string;
  disabled: boolean;
}) {
  const { upload, start, retry, cancel } = useFileUpload();
  const [pickerOpen, setPickerOpen] = useState(false);
  const [sending, setSending] = useState(false);
  const [sendError, setSendError] = useState('');
  const target = upload.target;
  const activeTarget = target === 'image' || target === 'file' || target === 'sticker' ? target : null;
  const readyFile = upload.phase === 'ready' ? upload.file : null;
  const invalidImage = Boolean(readyFile && target === 'image' && !isSafeImageMime(readyFile.content_type));
  const rejectedImage = activeTarget === 'image'
    && (upload.error?.code === 'unsupported_media_type' || upload.error?.code === 'image_invalid');
  const percent = upload.total > 0 ? Math.min(100, Math.round((upload.sent / upload.total) * 100)) : 0;

  function choose(next: Exclude<UploadTarget, 'room_avatar'>) {
    setPickerOpen(false);
    setSendError('');
    void start(next);
  }

  async function send() {
    if (!readyFile || !activeTarget || sending || disabled || invalidImage) return;
    setSending(true);
    setSendError('');
    try {
      await chatSession.sendMessage(
        roomId,
        canonicalFileContent(readyFile.id),
        contentTypeFor(activeTarget),
      );
      if (activeTarget === 'sticker') {
        void recordRecentSticker(accountId, { kind: 'image', fileId: readyFile.id }).catch(() => {});
      }
      cancel();
    } catch (caught) {
      setSendError(errorText(caught));
    } finally {
      setSending(false);
    }
  }

  return (
    <div className="contents">
        <Popover open={pickerOpen} onOpenChange={setPickerOpen}>
          <PopoverTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="col-start-2 row-start-1 text-muted-foreground [&_svg]:size-6"
              disabled={disabled || upload.phase !== 'idle'}
              aria-label="添加附件"
            >
              <Paperclip aria-hidden="true" />
            </Button>
          </PopoverTrigger>
          <PopoverContent align="start" className="w-56 p-2" aria-label="选择附件类型">
            <div className="flex flex-col gap-1">
              <Button type="button" variant="ghost" className="h-11 justify-start" onClick={() => choose('image')}>
                <ImageIcon aria-hidden="true" />图片
              </Button>
              <Button type="button" variant="ghost" className="h-11 justify-start" onClick={() => choose('file')}>
                <FileText aria-hidden="true" />文件
              </Button>
              <Button
                type="button"
                variant="ghost"
                className="h-11 justify-start"
                aria-label="上传图片作为表情发送"
                onClick={() => choose('sticker')}
              >
                <Sticker aria-hidden="true" />表情
              </Button>
            </div>
          </PopoverContent>
        </Popover>
      {(upload.phase !== 'idle' || sendError) && (
      <div className="col-span-full row-start-2 flex flex-col gap-2 pt-2">
        {upload.phase === 'picking' && (
          <span className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在选择文件…
          </span>
        )}
        {upload.phase === 'uploading' && upload.local && (
          <span className="text-sm text-muted-foreground" role="status">
            {upload.local.name} · {formatFileSize(upload.sent)} / {formatFileSize(upload.total)} · 上传中 {percent}%
          </span>
        )}
        {upload.phase === 'processing' && upload.local && (
          <span className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            处理中…
          </span>
        )}
      {(upload.phase === 'uploading' || upload.phase === 'processing') && (
        <div className="flex flex-wrap items-center gap-2">
          <Progress
            value={upload.phase === 'processing' ? 100 : percent}
            aria-label="上传进度"
            className="min-w-24 flex-1"
          />
          <Button type="button" variant="outline" className="h-11" onClick={cancel}>取消上传</Button>
        </div>
      )}
      {upload.phase === 'ready' && readyFile && activeTarget && (
        <div className="flex flex-wrap items-center gap-2 rounded-md border bg-background p-2">
          {activeTarget !== 'file' && isSafeImageMime(readyFile.content_type) && upload.uploadId && (
            <OwnedUploadPreview file={readyFile} uploadId={upload.uploadId} />
          )}
          {activeTarget === 'file' && (
            <div className="flex size-12 shrink-0 items-center justify-center rounded-md bg-muted">
              <FileText className="size-5 text-muted-foreground" aria-hidden="true" />
            </div>
          )}
          <div className="min-w-0 flex-1">
            <p className="break-words text-sm">{readyFile.name}</p>
            <p className="text-xs text-muted-foreground">
              {TARGET_LABEL[activeTarget]} · {formatFileSize(readyFile.size)}
            </p>
          </div>
          {invalidImage ? (
            <div className="flex w-full flex-wrap items-center gap-2" role="alert">
              <span className="text-sm text-destructive">{INVALID_IMAGE_MESSAGE}</span>
              <Button
                type="button"
                variant="outline"
                className="h-11"
                onClick={() => { cancel(); setSendError(''); void start('image'); }}
              >
                重新选择
              </Button>
              <Button type="button" variant="ghost" className="h-11" onClick={cancel}>移除</Button>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                type="button"
                className="h-11"
                disabled={sending || disabled}
                aria-busy={sending}
                onClick={() => void send()}
              >
                {sending ? '发送中…' : `发送${TARGET_LABEL[activeTarget]}${activeTarget === 'sticker' ? '' : '消息'}`}
              </Button>
              <Button type="button" variant="ghost" className="h-11" disabled={sending} onClick={cancel}>
                移除
              </Button>
            </div>
          )}
        </div>
      )}
      {upload.phase === 'failed' && upload.error && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>上传失败</AlertTitle>
          <AlertDescription className="flex flex-wrap items-center gap-2">
            <span>{rejectedImage ? INVALID_IMAGE_MESSAGE : upload.error.message}</span>
            {upload.retryable && (
              <Button type="button" variant="outline" className="h-11" onClick={() => void retry()}>
                重试
              </Button>
            )}
            {!upload.retryable && activeTarget && (
              <Button
                type="button"
                variant="outline"
                className="h-11"
                onClick={() => { cancel(); setSendError(''); void start(activeTarget); }}
              >
                重新选择
              </Button>
            )}
            <Button type="button" variant="ghost" className="h-11" onClick={cancel}>移除</Button>
          </AlertDescription>
        </Alert>
      )}
      {sendError && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>无法发送</AlertTitle>
          <AlertDescription>{sendError}</AlertDescription>
        </Alert>
      )}
      </div>
      )}
    </div>
  );
}
