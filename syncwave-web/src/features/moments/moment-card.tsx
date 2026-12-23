import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Heart, ImageOff, LoaderCircle, MessageCircle, MoreHorizontal, Play } from 'lucide-react';
import type { MomentMediaView, MomentView } from '../../shared/api/moments-types';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Badge } from '../../shared/ui/badge';
import { Button } from '../../shared/ui/button';
import { cn } from '../../shared/lib/utils';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '../../shared/ui/dropdown-menu';
import { useFileImage } from '../files/use-file-image';
import { useDeleteMoment, useMomentLike } from './queries';
import { momentTimeText, momentTimelineTimeText, visibilityText } from './model';
import { useMomentsStore } from './store';
import { MomentUserAvatar, useMomentUserName } from './moments-user';
import { CommentContent } from './comment-thread';
import { MomentLikesDialog } from './likes-dialog';
import { momentsErrorText } from './format';

function MomentImageTile({
  momentId,
  media,
  onOpen,
  tileClass,
  fullImage,
}: {
  momentId: string;
  media: MomentMediaView;
  onOpen: () => void;
  tileClass: string;
  fullImage: boolean;
}) {
  const image = useFileImage({
    fileId: media.file_id,
    context: { kind: 'moment', momentId },
    variant: 'thumbnail',
  });
  if (image.status === 'ready') {
    return (
      <Button
        type="button"
        variant="ghost"
        className={cn(
          'block overflow-hidden rounded-sm border bg-muted/50 p-0',
          fullImage ? 'h-auto min-h-11 w-fit min-w-11 max-w-full' : tileClass,
        )}
        aria-label="查看朋友圈图片"
        onClick={onOpen}
      >
        <img
          src={image.url}
          alt="朋友圈图片"
          className={fullImage ? 'block h-auto max-h-[300px] w-auto max-w-full object-contain' : 'size-full object-cover'}
          draggable={false}
        />
      </Button>
    );
  }
  if (image.status === 'loading') {
    return (
      <div className={cn("flex w-full items-center justify-center rounded-md bg-muted", tileClass)} role="status" aria-label="图片加载中">
        <LoaderCircle className="size-4 animate-spin text-muted-foreground motion-reduce:animate-none" aria-hidden="true" />
      </div>
    );
  }
  if (image.status === 'error') {
    return (
      <div className={cn("flex w-full flex-col items-center justify-center gap-1 rounded-md bg-muted p-1 text-center text-xs text-muted-foreground", tileClass)} role="alert">
        <ImageOff className="size-4" aria-hidden="true" />
        <span>图片不可用</span>
        <Button type="button" variant="outline" size="sm" aria-label="重试加载图片" onClick={image.retry}>
          重试
        </Button>
      </div>
    );
  }
  return null;
}

function MomentMediaGrid({ moment, timeline }: { moment: MomentView; timeline: boolean }) {
  const openViewer = useMomentsStore(state => state.openViewer);
  if (moment.media.length === 0) return null;
  const video = moment.media.find(item => item.kind === 'video');
  if (video) {
    return (
      <Button
        type="button"
        variant="ghost"
        className="flex aspect-video h-auto min-h-11 w-full max-w-md flex-col justify-center gap-3 overflow-hidden rounded-xl border bg-muted text-sm text-muted-foreground [&_svg]:size-8"
        aria-label="播放朋友圈视频"
        onClick={() => openViewer({ momentId: moment.id, fileId: video.file_id, kind: 'video' })}
      >
        <Play aria-hidden="true" />
        <span>播放视频</span>
      </Button>
    );
  }
  const count = moment.media.length;
  const fullImage = timeline && count === 1;
  const gridClass = count === 1
    ? timeline ? 'grid-cols-1 max-w-sm' : 'grid-cols-1 max-w-xs'
    : count === 2
      ? 'grid-cols-2 max-w-sm'
      : timeline ? 'grid-cols-2 max-w-[368px] sm:grid-cols-3' : 'grid-cols-2 sm:grid-cols-3';
  return (
    <div className={cn('grid', timeline ? 'gap-1' : 'gap-2', gridClass)} role="group" aria-label={`朋友圈图片，共 ${count} 张`}>
      {moment.media.map(media => (
        <MomentImageTile
          key={`${media.position}-${media.file_id}`}
          momentId={moment.id}
          media={media}
          fullImage={fullImage}
          tileClass={fullImage ? 'aspect-[4/3] h-auto w-full' : 'aspect-square h-auto w-full'}
          onOpen={() => openViewer({ momentId: moment.id, fileId: media.file_id, kind: 'image' })}
        />
      ))}
    </div>
  );
}

function TimelineText({ id, content }: { id: string; content: string }) {
  const text = useRef<HTMLParagraphElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [truncated, setTruncated] = useState(false);

  useEffect(() => {
    const element = text.current;
    if (!element || expanded) return;
    const update = () => setTruncated(element.scrollHeight > element.clientHeight + 1);
    const observer = new ResizeObserver(update);
    update();
    observer.observe(element);
    return () => observer.disconnect();
  }, [content, expanded]);

  return (
    <div>
      <p
        ref={text}
        id={id}
        className={cn('whitespace-pre-wrap wrap-break-word text-[15px] leading-6', !expanded && 'line-clamp-4')}
      >
        {content}
      </p>
      {(truncated || expanded) && (
        <Button variant="link" className="h-11 px-0" aria-controls={id} aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>
          {expanded ? '收起' : '全文'}
        </Button>
      )}
    </div>
  );
}

function MomentAuthor({
  authorId,
  name,
  onOpenUser,
}: {
  authorId: string;
  name: string;
  onOpenUser?: (userId: string) => void;
}) {
  if (!onOpenUser) {
    return (
      <div className="flex min-w-0 items-center gap-2">
        <MomentUserAvatar userId={authorId} />
        <span className="truncate text-sm font-medium">{name}</span>
      </div>
    );
  }
  return (
    <Button
      type="button"
      variant="ghost"
      className="h-11 min-w-0 justify-start gap-2 px-1"
      aria-label={`查看${name}的朋友圈`}
      onClick={() => onOpenUser(authorId)}
    >
      <MomentUserAvatar userId={authorId} />
      <span className="truncate text-sm font-medium">{name}</span>
    </Button>
  );
}

export function MomentCard({
  moment,
  viewerId,
  detail = false,
  timeline = false,
  onOpenDetail,
  onOpenUser,
  onDeleted,
  children,
}: {
  moment: MomentView;
  viewerId: string;
  detail?: boolean;
  timeline?: boolean;
  onOpenDetail?: () => void;
  onOpenUser?: (userId: string) => void;
  onDeleted?: () => void;
  children?: ReactNode;
}) {
  const like = useMomentLike();
  const remove = useDeleteMoment();
  const [likesOpen, setLikesOpen] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleteError, setDeleteError] = useState('');
  const isAuthor = moment.author_id === viewerId;
  const authorName = useMomentUserName(moment.author_id);
  const comments = detail ? [] : timeline ? moment.comments_preview.slice(0, 2) : moment.comments_preview;
  const showInteractionPreview = (timeline ? moment.like_count > 0 : moment.likes_preview.length > 0) || comments.length > 0;
  const likeNames = moment.likes_preview.map((item, index) => (
    <span key={item.user_id} className="inline-flex max-w-full items-baseline gap-1">
      {index > 0 && <span className="text-muted-foreground">、</span>}
      <LikeUserName userId={item.user_id} />
    </span>
  ));

  function toggleLike() {
    if (like.isPending) return;
    like.mutate({ momentId: moment.id, liked: !moment.viewer_liked });
  }

  async function confirmDeleteMoment() {
    if (remove.isPending) return;
    setDeleteError('');
    try {
      await remove.mutateAsync(moment.id);
      setConfirmDelete(false);
      onDeleted?.();
    } catch (error) {
      setDeleteError(momentsErrorText(error));
    }
  }

  return (
    <article
      className={cn(
        'text-card-foreground',
        timeline ? 'grid grid-cols-[44px_minmax(0,1fr)] gap-x-3 border-b py-5 sm:gap-x-4'
          : 'flex flex-col gap-3 rounded-lg border bg-card p-4',
      )}
      data-moment-id={moment.id}
      aria-label="朋友圈动态"
    >
      {timeline && (
        <Button
          variant="ghost"
          size="icon"
          className="self-start rounded-md p-0"
          aria-label={'查看' + authorName + '的朋友圈'}
          onClick={() => onOpenUser?.(moment.author_id)}
        >
          <MomentUserAvatar userId={moment.author_id} className="size-11 rounded-md" />
        </Button>
      )}
      <div className="flex min-w-0 flex-col gap-3">
        <header className="flex min-w-0 items-start justify-between gap-2">
          <div className="flex min-w-0 flex-col gap-1">
            {timeline ? (
              <div className="flex min-w-0 flex-wrap items-center gap-2">
                <span className="min-w-0 wrap-break-word text-[15px] font-medium text-primary">{authorName}</span>
                {isAuthor && moment.visibility !== 'friends' && (
                  <Badge variant="secondary">{visibilityText(moment.visibility)}</Badge>
                )}
              </div>
            ) : (
              <MomentAuthor authorId={moment.author_id} name={authorName} onOpenUser={onOpenUser} />
            )}
            {!timeline && <div className="flex flex-wrap items-center gap-2">
              <time className="text-xs text-muted-foreground" dateTime={moment.created_at} title={momentTimeText(moment.created_at)}>
                {momentTimeText(moment.created_at)}
              </time>
              {!timeline && isAuthor && moment.visibility !== 'friends' && (
                <Badge variant="secondary">{visibilityText(moment.visibility)}</Badge>
              )}
            </div>}
          </div>
          {!timeline && isAuthor && (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="ghost" size="icon" aria-label="更多操作" className="shrink-0 text-muted-foreground">
                  <MoreHorizontal aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => { setDeleteError(''); setConfirmDelete(true); }}
                >
                  删除动态
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
        </header>
        {moment.content.length > 0 && (timeline
          ? <TimelineText id={'moment-text-' + moment.id} content={moment.content} />
          : <p className="whitespace-pre-wrap wrap-break-word text-sm leading-6">{moment.content}</p>)}
        <MomentMediaGrid moment={moment} timeline={timeline} />
        {timeline ? (
          <footer className="flex items-center justify-between gap-2">
            <time className="text-sm text-muted-foreground" dateTime={moment.created_at} title={momentTimeText(moment.created_at)}>
              {momentTimelineTimeText(moment.created_at)}
            </time>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="ghost" size="icon" aria-label="更多操作" className="shrink-0 rounded-lg bg-muted text-muted-foreground">
                  <MoreHorizontal aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem disabled={like.isPending} onSelect={toggleLike}>
                  <Heart aria-hidden="true" />{moment.viewer_liked ? '取消点赞' : '点赞'}
                </DropdownMenuItem>
                {onOpenDetail && (
                  <DropdownMenuItem onSelect={onOpenDetail}>
                    <MessageCircle aria-hidden="true" />{moment.comment_count ? '评论 ' + moment.comment_count : '评论'}
                  </DropdownMenuItem>
                )}
                {isAuthor && (
                  <DropdownMenuItem variant="destructive" onSelect={() => { setDeleteError(''); setConfirmDelete(true); }}>
                    删除动态
                  </DropdownMenuItem>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          </footer>
        ) : (
        <footer className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <Button
            type="button"
            variant="ghost"
            className={cn('h-11 px-3', moment.viewer_liked && 'text-primary')}
            aria-pressed={moment.viewer_liked}
            aria-label={moment.viewer_liked ? '取消点赞' : '点赞'}
            disabled={like.isPending}
            aria-busy={like.isPending}
            onClick={toggleLike}
          >
            <Heart className={moment.viewer_liked ? 'fill-current' : undefined} aria-hidden="true" />
            {moment.viewer_liked ? '已赞' : '点赞'}
          </Button>
          {!detail && onOpenDetail && (
            <Button
              type="button"
              variant="ghost"
              className="h-11 px-3"
              onClick={onOpenDetail}
            >
              <MessageCircle aria-hidden="true" />
              {moment.comment_count > 0 ? '评论 ' + moment.comment_count : '评论'}
            </Button>
          )}
          {moment.like_count > 0 && (
            <Button
              type="button"
              variant="link"
              className="h-11 px-1 text-muted-foreground"
              aria-label={'查看点赞列表，共 ' + moment.like_count + ' 人'}
              onClick={() => setLikesOpen(true)}
            >
              {moment.like_count} 人赞过
            </Button>
          )}
        </footer>)}
        {showInteractionPreview && (
          <div className="flex flex-col gap-1 rounded-md bg-muted px-2">
            {timeline && moment.like_count > 0 && (
              <Button
                type="button"
                variant="ghost"
                className="h-auto min-h-11 min-w-0 justify-start whitespace-normal px-1 text-left text-secondary-foreground"
                aria-label={'查看点赞列表，共 ' + moment.like_count + ' 人'}
                onClick={() => setLikesOpen(true)}
              >
                <Heart aria-hidden="true" />
                <span className="flex min-w-0 flex-wrap items-baseline gap-1">
                  {likeNames}
                  {moment.like_count > likeNames.length && <span>{likeNames.length > 0 ? '等 ' : ''}{moment.like_count} 人赞过</span>}
                </span>
              </Button>
            )}
            {!timeline && moment.likes_preview.length > 0 && (
              <div className="flex flex-wrap items-baseline gap-1 text-sm">
                <Heart className="mr-1 size-4 self-center text-muted-foreground" aria-hidden="true" />
                {likeNames}
                {moment.like_count > moment.likes_preview.length && (
                  <span className="text-muted-foreground">等 {moment.like_count} 人</span>
                )}
              </div>
            )}
            {comments.length > 0 && (
              <div className={cn('flex flex-col gap-2 px-1 py-2', moment.like_count > 0 && 'border-t')}>
                {comments.map(comment => <CommentContent key={comment.id} comment={comment} compact={timeline} />)}
              </div>
            )}
            {comments.length > 0 && moment.comment_count > comments.length && onOpenDetail && (
              <Button type="button" variant="link" className="h-11 self-start px-0" onClick={onOpenDetail}>
                查看全部 {moment.comment_count} 条评论
              </Button>
            )}
          </div>
        )}
        {like.isError && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>点赞失败</AlertTitle>
            <AlertDescription>{momentsErrorText(like.error)}</AlertDescription>
          </Alert>
        )}
        {children}
      </div>
      <MomentLikesDialog momentId={moment.id} open={likesOpen} onOpenChange={setLikesOpen} />
      <ConfirmDialog
        open={confirmDelete}
        onOpenChange={value => { if (!remove.isPending) setConfirmDelete(value); }}
        title="删除动态"
        description="删除后动态及其媒体将对所有人不可见，且无法恢复。"
        confirmLabel="删除动态"
        destructive
        pending={remove.isPending}
        error={deleteError}
        onConfirm={() => void confirmDeleteMoment()}
      />
    </article>
  );
}

function LikeUserName({ userId }: { userId: string }) {
  const name = useMomentUserName(userId);
  return <span className="font-medium">{name}</span>;
}
