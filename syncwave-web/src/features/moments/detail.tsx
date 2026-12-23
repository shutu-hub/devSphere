import { useLocation, useNavigate } from 'react-router-dom';
import { ArrowLeft, LoaderCircle } from 'lucide-react';
import type { AuthUser } from '../../shared/api/desktop';
import { Alert, AlertDescription, AlertTitle } from '../../shared/ui/alert';
import { Button } from '../../shared/ui/button';
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from '../../shared/ui/empty';
import { MomentCard } from './moment-card';
import { MomentCommentsSection } from './comment-thread';
import { useMoment } from './queries';
import { momentsErrorCode, momentsErrorText } from './format';

export function MomentDetail({
  user,
  momentId,
}: {
  user: AuthUser;
  momentId: string;
}) {
  const navigate = useNavigate();
  const location = useLocation();
  const moment = useMoment(momentId);

  if (moment.isPending) {
    return (
      <div className="flex min-h-0 flex-1 items-center justify-center p-6" role="status">
        <LoaderCircle className="mr-2 size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        <span className="text-sm text-muted-foreground">正在加载动态…</span>
      </div>
    );
  }
  if (moment.isError) {
    const code = momentsErrorCode(moment.error);
    if (code === 'moment_not_found' || code === 'invalid_request') {
      return (
        <Empty className="min-h-0 flex-1">
          <EmptyHeader>
            <EmptyMedia variant="icon"><ArrowLeft aria-hidden="true" /></EmptyMedia>
            <EmptyTitle>动态不存在或已不可见</EmptyTitle>
          </EmptyHeader>
          <EmptyContent>
            <Button type="button" variant="outline" className="h-11" onClick={() => navigate('/moments')}>
              返回朋友圈
            </Button>
          </EmptyContent>
        </Empty>
      );
    }
    return (
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <div className="mx-auto max-w-2xl">
          <Alert variant="destructive" role="alert">
            <AlertTitle>朋友圈加载失败</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              {momentsErrorText(moment.error)}
              <Button type="button" variant="outline" className="h-11" onClick={() => void moment.refetch()}>
                重试
              </Button>
            </AlertDescription>
          </Alert>
        </div>
      </div>
    );
  }
  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="relative mx-auto w-full max-w-[720px] px-4 pt-5 pb-10 sm:px-6">
        <MomentCard
          moment={moment.data}
          viewerId={user.id}
          detail
          onOpenUser={userId => navigate(`/moments/users/${userId}`)}
          onDeleted={() => navigate('/moments')}
        >
          <MomentCommentsSection
            moment={moment.data}
            viewerId={user.id}
            focusComposer={location.state?.focusComment === true}
          />
        </MomentCard>
      </div>
    </div>
  );
}
