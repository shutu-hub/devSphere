import { useState } from 'react';
import { ImageOff, LoaderCircle, VideoOff } from 'lucide-react';
import type { MomentMediaView } from '../../shared/api/moments-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '../../shared/ui/dialog';
import { useFileImage } from '../files/use-file-image';
import { useFileVideo } from '../files/use-file-video';
import { useMoment } from './queries';
import { useMomentsStore } from './store';
import { momentsErrorText } from './format';

function MomentImageViewer({ fileId, momentId }: { fileId: string; momentId: string }) {
  const [variant, setVariant] = useState<'original' | 'thumbnail'>('original');
  const image = useFileImage({
    fileId,
    context: { kind: 'moment', momentId },
    variant,
  });
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2" role="group" aria-label="图片清晰度">
        <Button
          type="button"
          variant={variant === 'original' ? 'secondary' : 'outline'}
          className="h-11"
          aria-pressed={variant === 'original'}
          onClick={() => setVariant('original')}
        >
          原图
        </Button>
        <Button
          type="button"
          variant={variant === 'thumbnail' ? 'secondary' : 'outline'}
          className="h-11"
          aria-pressed={variant === 'thumbnail'}
          onClick={() => setVariant('thumbnail')}
        >
          缩略图
        </Button>
      </div>
      <div className="flex min-h-48 items-center justify-center rounded-md bg-muted/40 p-2">
        {image.status === 'loading' && (
          <div className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            正在加载图片…
          </div>
        )}
        {image.status === 'error' && (
          <div className="flex flex-col items-center gap-2 text-center" role="alert">
            <ImageOff className="size-5 text-muted-foreground" aria-hidden="true" />
            <p className="text-sm text-muted-foreground">{momentsErrorText(image.error)}</p>
            <Button type="button" variant="outline" className="h-11" onClick={image.retry}>
              重试
            </Button>
          </div>
        )}
        {image.status === 'ready' && (
          <img
            src={image.url}
            alt="朋友圈图片"
            className="max-h-[65vh] w-auto max-w-full rounded-md object-contain"
            draggable={false}
          />
        )}
      </div>
    </div>
  );
}

function MomentVideoViewer({ fileId, momentId }: { fileId: string; momentId: string }) {
  const video = useFileVideo({
    fileId,
    context: { kind: 'moment', momentId },
  });
  return (
    <div className="flex min-h-48 items-center justify-center rounded-md bg-muted/40 p-2">
      {video.status === 'loading' && (
        <div className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载视频…
        </div>
      )}
      {video.status === 'error' && (
        <div className="flex flex-col items-center gap-2 text-center" role="alert">
          <VideoOff className="size-5 text-muted-foreground" aria-hidden="true" />
          <p className="text-sm text-muted-foreground">{momentsErrorText(video.error)}</p>
          <Button type="button" variant="outline" className="h-11" onClick={video.retry}>
            重试
          </Button>
        </div>
      )}
      {video.status === 'ready' && (
        <video
          controls
          preload="metadata"
          src={video.url}
          aria-label="朋友圈视频"
          className="max-h-[65vh] w-full rounded-md bg-background"
        />
      )}
    </div>
  );
}

function ViewerBody({ media, momentId }: { media: MomentMediaView; momentId: string }) {
  if (media.kind === 'video') return <MomentVideoViewer fileId={media.file_id} momentId={momentId} />;
  return <MomentImageViewer fileId={media.file_id} momentId={momentId} />;
}

export function MomentMediaViewer() {
  const viewer = useMomentsStore(state => state.viewer);
  const closeViewer = useMomentsStore(state => state.closeViewer);
  const openViewer = useMomentsStore(state => state.openViewer);
  const moment = useMoment(viewer?.momentId ?? null, Boolean(viewer));
  const media = moment.data?.media ?? [];
  const index = viewer ? media.findIndex(item => item.file_id === viewer.fileId) : -1;
  const previous = index > 0 ? media[index - 1] : index === 0 && media.length > 1 ? media[media.length - 1] : null;
  const next = index >= 0 && media.length > 1 ? media[(index + 1) % media.length] : null;

  return (
    <Dialog open={Boolean(viewer)} onOpenChange={value => { if (!value) closeViewer(); }}>
      <DialogContent className="max-h-[90vh] w-[calc(100vw-2rem)] max-w-4xl overflow-y-auto" closeLabel="关闭媒体查看">
        <DialogHeader>
          <DialogTitle>查看媒体</DialogTitle>
          <DialogDescription className="sr-only">朋友圈图片或视频</DialogDescription>
        </DialogHeader>
        {viewer && (
          <>
            {index >= 0 && media[index] ? (
              <ViewerBody key={viewer.fileId} media={media[index]!} momentId={viewer.momentId} />
            ) : (
              <Alert role="status">
                <AlertTitle>媒体不可用</AlertTitle>
                <AlertDescription>{moment.isError ? momentsErrorText(moment.error) : '该媒体已不可查看。'}</AlertDescription>
              </Alert>
            )}
            {media.length > 1 && (
              <div className="flex items-center justify-between gap-2">
                <Button
                  type="button"
                  variant="outline"
                  className="h-11"
                  disabled={!previous}
                  onClick={() => previous && openViewer({
                    momentId: viewer.momentId,
                    fileId: previous.file_id,
                    kind: previous.kind,
                  })}
                >
                  上一张
                </Button>
                <span className="text-sm text-muted-foreground">
                  {index >= 0 ? `${index + 1} / ${media.length}` : ''}
                </span>
                <Button
                  type="button"
                  variant="outline"
                  className="h-11"
                  disabled={!next}
                  onClick={() => next && openViewer({
                    momentId: viewer.momentId,
                    fileId: next.file_id,
                    kind: next.kind,
                  })}
                >
                  下一张
                </Button>
              </div>
            )}
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}
