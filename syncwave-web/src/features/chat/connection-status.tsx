import { useChatStore } from './chat-store';
import { chatSession } from './session-runtime';
import { Badge } from '../../shared/ui/badge';
import { Button } from '../../shared/ui/button';
import { cn } from '../../shared/lib/utils';

export function ConnectionStatus({ className }: { className?: string }) {
  const connection = useChatStore(state => state.connection);
  const stale = useChatStore(state => state.stale);
  const rebuilding = useChatStore(state => state.syncRebuilding);
  let label = '';
  if (connection.status === 'connecting') label = '连接中…';
  else if (connection.status === 'reconnecting') label = '重连中…';
  else if (connection.status === 'offline') label = '离线';
  else if (connection.status === 'terminal') {
    label = connection.terminalCode === 4401
      ? '会话已失效'
      : connection.terminalCode === 1008
        ? '当前客户端与服务版本不兼容，请更新后重试。'
        : '实时连接异常';
  }
  else if (connection.status === 'open' && (stale || rebuilding)) label = '正在同步…';
  if (!label) return null;
  return (
    <div className={cn('flex min-w-0 flex-wrap items-center gap-2', className)} aria-live="polite">
      <Badge variant="outline" className="max-w-full whitespace-normal" role="status">{label}</Badge>
      {connection.status === 'offline' && (
        <Button type="button" variant="outline" className="h-11" onClick={() => chatSession.manualReconnect()}>
          重新连接
        </Button>
      )}
    </div>
  );
}
