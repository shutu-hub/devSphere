import { useRef, useState, type FormEvent } from 'react';
import { LoaderCircle } from 'lucide-react';
import type { CommentThreadView, CommentView, MomentView } from '../../shared/api/moments-types';
import { charLength, validateCommentsInput, MOMENT_COMMENT_MAX } from '../../shared/api/moments-validation';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { cn } from '../../shared/lib/utils';
import { Button } from '../../shared/ui/button';
import { ConfirmDialog } from '../../shared/components/confirm-dialog';
import { Textarea } from '../../shared/ui/textarea';
import { useCommentReplies, useCreateComment, useDeleteComment, useMomentComments } from './queries';
import { flattenCommentThreads, flattenPageItems, momentTimeText } from './model';
import { MomentUserName } from './moments-user';
import { momentsErrorText } from './format';

export type CommentReplyTarget = {
  replyToCommentId: string;
  replyToUserId: string;
};

type DeleteTarget = {
  commentId: string;
  isRoot: boolean;
};

export function CommentContent({
  comment,
  compact = false,
  onReply,
  onDelete,
  replyLabel,
}: {
  comment: CommentView;
  compact?: boolean;
  onReply?: () => void;
  onDelete?: () => void;
  replyLabel?: string;
}) {
  return (
    <div className={cn('flex min-w-0 gap-1 text-sm', compact ? 'flex-wrap items-baseline gap-x-2' : 'flex-col')}>
      <div className="flex min-w-0 flex-wrap items-baseline gap-1 wrap-break-word">
        <MomentUserName userId={comment.author_id} />
        {comment.reply_to_user_id && (
          <>
            <span className="text-muted-foreground">回复</span>
            <MomentUserName userId={comment.reply_to_user_id} />
          </>
        )}
        {!compact && (
          <time className="text-xs text-muted-foreground" dateTime={comment.created_at}>
            {momentTimeText(comment.created_at)}
          </time>
        )}
      </div>
      <p className="min-w-0 max-w-full whitespace-pre-wrap wrap-break-word">{comment.content}</p>
      {(onReply || onDelete) && (
        <div className="flex flex-wrap gap-1">
          {onReply && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              aria-label={replyLabel ?? '回复评论'}
              onClick={onReply}
            >
              回复
            </Button>
          )}
          {onDelete && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="text-muted-foreground"
              aria-label="删除评论"
              onClick={onDelete}
            >
              删除
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

function CommentThread({
  moment,
  viewerId,
  thread,
  onReply,
  onDeleteRequest,
}: {
  moment: MomentView;
  viewerId: string;
  thread: CommentThreadView;
  onReply: (target: CommentReplyTarget) => void;
  onDeleteRequest: (target: DeleteTarget) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const replies = useCommentReplies(moment.id, thread.comment.id, expanded);
  const replyItems = flattenPageItems(replies.data?.pages);
  const root = thread.comment;
  const canDeleteRoot = root.author_id === viewerId || moment.author_id === viewerId;
  const replyCount = thread.reply_count;

  return (
    <li className="flex flex-col gap-2 border-b py-3 last:border-b-0">
      <CommentContent
        comment={root}
        onReply={() => onReply({ replyToCommentId: root.id, replyToUserId: root.author_id })}
        onDelete={canDeleteRoot ? () => onDeleteRequest({ commentId: root.id, isRoot: true }) : undefined}
        replyLabel="回复这条评论"
      />
      {replyCount > 0 && !expanded && (
        <div className="ml-4 flex flex-col gap-2 border-l pl-3">
          {thread.latest_replies.map(reply => (
            <CommentContent key={reply.id} comment={reply} />
          ))}
          <Button
            type="button"
            variant="link"
            size="sm"
            className="w-fit px-0"
            onClick={() => setExpanded(true)}
          >
            查看全部 {replyCount} 条回复
          </Button>
        </div>
      )}
      {replyCount > 0 && expanded && (
        <div className="ml-4 flex flex-col gap-3 border-l pl-3">
          {replies.isPending && (
            <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
              <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
              正在加载回复…
            </p>
          )}
          {replies.isError && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>回复加载失败</AlertTitle>
              <AlertDescription className="flex flex-col items-start gap-2">
                {momentsErrorText(replies.error)}
                <Button type="button" variant="outline" className="h-11" onClick={() => void replies.refetch()}>
                  重试
                </Button>
              </AlertDescription>
            </Alert>
          )}
          {replyItems.map(reply => (
            <CommentContent
              key={reply.id}
              comment={reply}
              onReply={() => onReply({ replyToCommentId: reply.id, replyToUserId: reply.author_id })}
              onDelete={reply.author_id === viewerId || moment.author_id === viewerId
                ? () => onDeleteRequest({ commentId: reply.id, isRoot: false })
                : undefined}
            />
          ))}
          {replies.isSuccess && replyItems.length === 0 && (
            <p className="text-sm text-muted-foreground">还没有回复。</p>
          )}
          {replies.hasNextPage && (
            <Button
              type="button"
              variant="outline"
              className="h-11 w-fit"
              disabled={replies.isFetchingNextPage}
              onClick={() => void replies.fetchNextPage()}
            >
              {replies.isFetchingNextPage ? '加载中…' : '加载更多回复'}
            </Button>
          )}
          {replies.isFetchNextPageError && (
            <Alert variant="destructive" role="alert">
              <AlertTitle>加载更多失败</AlertTitle>
              <AlertDescription className="flex flex-col items-start gap-2">
                {momentsErrorText(replies.error)}
                <Button type="button" variant="outline" className="h-11" onClick={() => void replies.fetchNextPage()}>
                  重试
                </Button>
              </AlertDescription>
            </Alert>
          )}
          <Button
            type="button"
            variant="link"
            size="sm"
            className="w-fit px-0"
            onClick={() => setExpanded(false)}
          >
            收起回复
          </Button>
        </div>
      )}
    </li>
  );
}

export function MomentCommentsSection({
  moment,
  viewerId,
  focusComposer = false,
}: {
  moment: MomentView;
  viewerId: string;
  focusComposer?: boolean;
}) {
  const comments = useMomentComments(moment.id);
  const threads = flattenCommentThreads(comments.data?.pages);
  const createComment = useCreateComment(moment.id);
  const deleteComment = useDeleteComment();
  const [text, setText] = useState('');
  const [replyTarget, setReplyTarget] = useState<CommentReplyTarget | null>(null);
  const [localError, setLocalError] = useState('');
  const [deleteTarget, setDeleteTarget] = useState<DeleteTarget | null>(null);
  const [deleteError, setDeleteError] = useState('');
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  function chooseReply(target: CommentReplyTarget) {
    setReplyTarget(target);
    setLocalError('');
    requestAnimationFrame(() => textareaRef.current?.focus());
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (createComment.isPending) return;
    const validation = validateCommentsInput({
      content: text,
      ...(replyTarget ? { reply_to_comment_id: replyTarget.replyToCommentId } : {}),
    });
    if (!validation.ok) {
      setLocalError(validation.message);
      return;
    }
    setLocalError('');
    createComment.mutate(
      {
        content: validation.content,
        ...(validation.replyTo ? { replyToCommentId: validation.replyTo } : {}),
      },
      {
        onSuccess: () => {
          setText('');
          setReplyTarget(null);
        },
      },
    );
  }

  async function confirmDelete() {
    if (!deleteTarget || deleteComment.isPending) return;
    setDeleteError('');
    try {
      await deleteComment.mutateAsync({ momentId: moment.id, commentId: deleteTarget.commentId });
      setDeleteTarget(null);
    } catch (error) {
      setDeleteError(momentsErrorText(error));
    }
  }

  const length = charLength(text);

  return (
    <section className="flex flex-col gap-3 border-t pt-4" aria-label="评论区">
      <h3 className="text-sm font-medium">评论 {moment.comment_count > 0 ? moment.comment_count : ''}</h3>
      {comments.isPending && (
        <p className="flex items-center gap-2 text-sm text-muted-foreground" role="status">
          <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
          正在加载评论…
        </p>
      )}
      {comments.isError && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>评论加载失败</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {momentsErrorText(comments.error)}
            <Button type="button" variant="outline" className="h-11" onClick={() => void comments.refetch()}>
              重试
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {comments.isSuccess && threads.length === 0 && (
        <p className="text-sm text-muted-foreground">还没有评论。</p>
      )}
      {threads.length > 0 && (
        <ul className="flex flex-col" aria-label="评论列表">
          {threads.map(thread => (
            <CommentThread
              key={thread.comment.id}
              moment={moment}
              viewerId={viewerId}
              thread={thread}
              onReply={chooseReply}
              onDeleteRequest={target => { setDeleteError(''); setDeleteTarget(target); }}
            />
          ))}
        </ul>
      )}
      {comments.hasNextPage && (
        <Button
          type="button"
          variant="outline"
          className="h-11 w-fit"
          disabled={comments.isFetchingNextPage}
          onClick={() => void comments.fetchNextPage()}
        >
          {comments.isFetchingNextPage ? '加载中…' : '加载更多评论'}
        </Button>
      )}
      {comments.isFetchNextPageError && (
        <Alert variant="destructive" role="alert">
          <AlertTitle>加载更多失败</AlertTitle>
          <AlertDescription className="flex flex-col items-start gap-2">
            {momentsErrorText(comments.error)}
            <Button type="button" variant="outline" className="h-11" onClick={() => void comments.fetchNextPage()}>
              重试
            </Button>
          </AlertDescription>
        </Alert>
      )}
      <form className="flex flex-col gap-2" onSubmit={submit}>
        {replyTarget && (
          <div className="flex items-center justify-between gap-2 text-sm">
            <span className="min-w-0 truncate">
              回复 <MomentUserName userId={replyTarget.replyToUserId} />
            </span>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => setReplyTarget(null)}
            >
              取消回复
            </Button>
          </div>
        )}
        <Textarea
          ref={textareaRef}
          autoFocus={focusComposer}
          value={text}
          disabled={createComment.isPending}
          aria-label={replyTarget ? '回复内容' : '评论内容'}
          placeholder={replyTarget ? '写下回复…' : '写评论…'}
          className="min-h-11"
          aria-describedby="comment-length-hint"
          onChange={event => {
            setText(event.target.value);
            if (localError) setLocalError('');
          }}
        />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span id="comment-length-hint" className={length > MOMENT_COMMENT_MAX ? 'text-xs text-destructive' : 'text-xs text-muted-foreground'}>
            {length}/{MOMENT_COMMENT_MAX}
          </span>
          <Button
            type="submit"
            className="h-11"
            disabled={createComment.isPending || length === 0 || length > MOMENT_COMMENT_MAX}
            aria-busy={createComment.isPending}
          >
            {createComment.isPending ? '发送中…' : replyTarget ? '回复' : '发表评论'}
          </Button>
        </div>
        {(localError || createComment.isError) && (
          <Alert variant="destructive" role="alert">
            <AlertTitle>无法发表评论</AlertTitle>
            <AlertDescription>{localError || momentsErrorText(createComment.error)}</AlertDescription>
          </Alert>
        )}
      </form>
      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onOpenChange={value => { if (!deleteComment.isPending) setDeleteTarget(value ? deleteTarget : null); }}
        title="删除评论"
        description={deleteTarget?.isRoot
          ? '删除后该评论及其全部回复都会消失。'
          : '删除后不可恢复。'}
        confirmLabel="删除评论"
        destructive
        pending={deleteComment.isPending}
        error={deleteError}
        onConfirm={() => void confirmDelete()}
      />
    </section>
  );
}
