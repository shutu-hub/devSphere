import { useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import { isSnowflakeId } from '../../shared/lib/snowflake-id';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyContent, EmptyHeader, EmptyTitle } from '../../shared/ui/empty';
import { MomentsFeed } from './feed';
import { MomentDetail } from './detail';
import { UserMomentsPage } from './user-page';
import { MomentComposer } from './composer';
import { MomentMediaViewer } from './media-viewer';

type MomentsView =
  | { kind: 'feed' }
  | { kind: 'moment'; momentId: string; valid: boolean }
  | { kind: 'user'; userId: string; valid: boolean };

function parseView(pathname: string): MomentsView {
  const userMatch = /^\/moments\/users\/([^/]+)\/?$/.exec(pathname);
  if (userMatch) {
    const userId = userMatch[1] ?? '';
    return { kind: 'user', userId, valid: isSnowflakeId(userId) };
  }
  const momentMatch = /^\/moments\/([^/]+)\/?$/.exec(pathname);
  if (momentMatch) {
    const momentId = momentMatch[1] ?? '';
    return { kind: 'moment', momentId, valid: isSnowflakeId(momentId) };
  }
  return { kind: 'feed' };
}

export function MomentsWorkspace({ user }: { user: AuthUser }) {
  const location = useLocation();
  const navigate = useNavigate();
  const [composerOpen, setComposerOpen] = useState(false);
  const view = parseView(location.pathname);
  const back = () => navigate('/moments');

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {view.kind !== 'feed' && (
        <header className="flex shrink-0 border-b bg-background">
          <div className="mx-auto grid h-14 w-full max-w-[880px] grid-cols-[44px_minmax(0,1fr)_44px] items-center gap-2 px-2 sm:px-4">
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label="返回朋友圈"
            onClick={back}
          >
            <ArrowLeft aria-hidden="true" />
          </Button>
          <h1 className="min-w-0 truncate text-center text-base font-semibold">
            {view.kind === 'moment' ? '动态详情' : '朋友圈'}
          </h1>
          </div>
        </header>
      )}
      <div className={view.kind === 'feed' ? 'flex min-h-0 flex-1' : 'hidden'}>
        <MomentsFeed user={user} onCompose={() => setComposerOpen(true)} />
      </div>
      {view.kind === 'moment' && (
        view.valid ? (
          <MomentDetail user={user} momentId={view.momentId} />
        ) : (
          <Empty className="min-h-0 flex-1">
            <EmptyHeader><EmptyTitle>动态不存在或已不可见</EmptyTitle></EmptyHeader>
            <EmptyContent>
              <Button type="button" variant="outline" className="h-11" onClick={back}>返回朋友圈</Button>
            </EmptyContent>
          </Empty>
        )
      )}
      {view.kind === 'user' && (
        view.valid ? (
          <UserMomentsPage
            user={user}
            userId={view.userId}
            onCompose={() => setComposerOpen(true)}
          />
        ) : (
          <Empty className="min-h-0 flex-1">
            <EmptyHeader><EmptyTitle>无法查看该用户的朋友圈</EmptyTitle></EmptyHeader>
            <EmptyContent>
              <Button type="button" variant="outline" className="h-11" onClick={back}>返回朋友圈</Button>
            </EmptyContent>
          </Empty>
        )
      )}
      <MomentComposer user={user} open={composerOpen} onOpenChange={setComposerOpen} />
      <MomentMediaViewer />
    </div>
  );
}
