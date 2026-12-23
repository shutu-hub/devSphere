import { useRef, useState } from 'react';
import { FileText, ImageOff, LoaderCircle } from 'lucide-react';
import type { FileView } from '../../shared/api/desktop';
import type { MessageView } from '../../shared/api/chat-types';
import { isSafeImageMime, type FileMessageContentType } from '../../shared/lib/file-content';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { BubbleContent } from '../../shared/ui/bubble';
import { Button } from '../../shared/ui/button';
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import { FileRequestError, useFileMetadata } from './file-metadata';
import { FileSaveButton } from './file-save-button';
import { useFileImage } from './use-file-image';
import { formatFileSize } from './format';

function retryableCode(code: string | undefined) {
  return code === 'network_error' || code === 'timeout' || code === 'dependency_unavailable';
}

function imageErrorText(error: { code: string; message: string }, contentType: 'image' | 'sticker') {
  if (error.code === 'file_unavailable') return contentType === 'sticker' ? '表情不可用。' : '图片不可用。';
  return error.message || (contentType === 'sticker' ? '表情不可用。' : '图片不可用。');
}

function ImagePreviewDialog({
  open,
  onOpenChange,
  view,
  messageId,
  contentType,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  view: FileView;
  messageId: string;
  contentType: 'image' | 'sticker';
}) {
  const image = useFileImage({
    fileId: view.id,
    context: { kind: 'message', messageId },
    variant: 'original',
    enabled: open,
  });
  const title = contentType === 'sticker' ? '表情预览' : '图片预览';
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] max-w-3xl overflow-y-auto" closeLabel="关闭预览">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription className="break-words">
            {view.name}
            {view.width !== null && view.height !== null ? ` · ${view.width}×${view.height}` : ''}
            {` · ${formatFileSize(view.size)}`}
          </DialogDescription>
        </DialogHeader>
        <div className="flex min-h-40 items-center justify-center rounded-md bg-muted/40 p-2">
          {image.status === 'loading' && (
            <span className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
              <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              正在加载图片…
            </span>
          )}
          {image.status === 'error' && (
            <div className="flex flex-col items-center gap-2 text-sm text-muted-foreground" role="alert">
              <ImageOff aria-hidden="true" className="size-6" />
              {imageErrorText(image.error, contentType)}
              {retryableCode(image.error.code) && (
                <Button type="button" variant="outline" className="h-11" onClick={image.retry}>
                  重试
                </Button>
              )}
            </div>
          )}
          {image.status === 'ready' && (
            <img
              src={image.url}
              alt={`${title}：${view.name}`}
              className="max-h-[60vh] max-w-full object-contain"
              draggable={false}
            />
          )}
        </div>
        <DialogFooter className="flex flex-wrap items-center justify-between gap-2">
          {contentType === 'image' ? (
            <FileSaveButton fileId={view.id} messageId={messageId} label="保存" />
          ) : <span />}
          <DialogClose asChild>
            <Button type="button" variant="outline" className="h-11">关闭</Button>
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function ImageMessageContent({
  view,
  message,
  contentType,
}: {
  view: FileView;
  message: MessageView;
  contentType: 'image' | 'sticker';
}) {
  const [previewOpen, setPreviewOpen] = useState(false);
  const previewTriggerRef = useRef<HTMLButtonElement>(null);
  const closePreview = (open: boolean) => {
    setPreviewOpen(open);
    if (!open) {
      setTimeout(() => previewTriggerRef.current?.focus(), 0);
    }
  };
  const media = useFileImage({
    fileId: view.id,
    context: { kind: 'message', messageId: message.id },
    variant: view.has_thumbnail ? 'thumbnail' : 'original',
    enabled: true,
  });
  if (!isSafeImageMime(view.content_type)) {
    return (
      <BubbleContent className="text-sm text-muted-foreground">
        {contentType === 'sticker' ? '表情不可用。' : '图片不可用。'}
      </BubbleContent>
    );
  }
  return (
    <>
      <BubbleContent className={contentType === 'sticker' ? 'p-1' : 'p-1'}>
        {media.status === 'loading' || media.status === 'idle' ? (
          <span className="flex items-center gap-2 px-2 py-1 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载{contentType === 'sticker' ? '表情' : '图片'}…
          </span>
        ) : media.status === 'error' ? (
          <span className="flex flex-col items-start gap-2 px-2 py-1 text-sm text-muted-foreground" role="alert">
            {imageErrorText(media.error, contentType)}
            {retryableCode(media.error.code) && (
              <Button type="button" variant="outline" className="h-11" onClick={media.retry}>
                重试
              </Button>
            )}
          </span>
        ) : (
          <button
            ref={previewTriggerRef}
            type="button"
            className="block cursor-zoom-in rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring"
            aria-label={`${contentType === 'sticker' ? '预览表情' : '预览图片'}：${view.name}`}
            onClick={() => setPreviewOpen(true)}
          >
            <img
              src={media.url}
              alt={`${contentType === 'sticker' ? '表情' : '图片'}：${view.name}`}
              className={contentType === 'sticker' ? 'max-h-36 w-auto max-w-full' : 'max-h-72 w-auto max-w-full'}
              loading="lazy"
              draggable={false}
            />
          </button>
        )}
      </BubbleContent>
      <ImagePreviewDialog
        open={previewOpen}
        onOpenChange={closePreview}
        view={view}
        messageId={message.id}
        contentType={contentType}
      />
    </>
  );
}

export function FileMessageContent({
  message,
  contentType,
  fileId,
}: {
  message: MessageView;
  contentType: FileMessageContentType;
  fileId: string;
}) {
  const metadata = useFileMetadata(message.room_id, message.id, fileId, true);
  if (metadata.isPending) {
    return (
      <BubbleContent className="text-sm text-muted-foreground">
        <span className="flex items-center gap-2" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载文件…
        </span>
      </BubbleContent>
    );
  }
  if (metadata.isError) {
    const error = metadata.error instanceof FileRequestError
      ? metadata.error.error
      : { code: 'invalid_response', message: '无法加载文件。' };
    return (
      <BubbleContent>
        <Alert variant="destructive" role="alert" className="border-0 p-0">
          <AlertTitle>无法加载文件</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {error.message}
            {retryableCode(error.code) && (
              <Button type="button" variant="outline" className="h-11" onClick={() => void metadata.refetch()}>
                重试
              </Button>
            )}
          </AlertDescription>
        </Alert>
      </BubbleContent>
    );
  }
  const view = metadata.data;
  if (!view) {
    return <BubbleContent className="text-sm text-muted-foreground">文件不可用。</BubbleContent>;
  }
  if (contentType === 'file') {
    return (
      <BubbleContent className="min-w-[220px] max-w-full">
        <div className="flex min-w-0 items-center gap-3">
          <FileText className="size-8 shrink-0 text-muted-foreground" aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <p className="break-words text-sm font-medium">{view.name}</p>
            <p className="break-words text-xs text-muted-foreground">
              {formatFileSize(view.size)} · {view.content_type}
            </p>
          </div>
        </div>
        <div className="mt-2">
          <FileSaveButton fileId={view.id} messageId={message.id} label="保存" />
        </div>
      </BubbleContent>
    );
  }
  return <ImageMessageContent view={view} message={message} contentType={contentType} />;
}
