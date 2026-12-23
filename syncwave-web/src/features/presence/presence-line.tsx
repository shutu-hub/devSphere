import { cn } from '../../shared/lib/utils';
import { usePresenceStatus, type PresenceEntry } from './presence-runtime';

const PLATFORM_LABELS: Record<string, string> = {
  win32: 'Windows',
  windows: 'Windows',
  darwin: 'macOS',
  macos: 'macOS',
  linux: 'Linux',
  ios: 'iOS',
  ipados: 'iPadOS',
  android: 'Android',
  web: 'Web',
  unknown: '未知平台',
};

function platformLabel(platform: string): string {
  return PLATFORM_LABELS[platform.toLowerCase()] ?? platform;
}

export function presenceLabel(entry: PresenceEntry | undefined): string {
  if (!entry || entry.state === 'loading') return '状态加载中…';
  if (entry.state === 'unavailable') return '状态不可用';
  if (entry.platforms.length === 0) return '离线';
  const labels = [...new Set(entry.platforms.map(platformLabel))];
  return `在线 · ${labels.join('、')}`;
}

export function PresenceLine({
  userId,
  className,
  compact = false,
  announce = false,
}: {
  userId: string;
  className?: string;
  compact?: boolean;
  announce?: boolean;
}) {
  const entry = usePresenceStatus(userId);
  const label = presenceLabel(entry);
  const dot = !entry || entry.state === 'loading'
    ? 'bg-muted-foreground/50 animate-pulse motion-reduce:animate-none'
    : entry.state === 'unavailable'
      ? 'bg-destructive'
      : entry.platforms.length > 0
        ? 'bg-primary'
        : 'bg-muted-foreground';
  return (
    <span
      className={cn('inline-flex min-w-0 max-w-full items-center gap-1.5 text-xs leading-5 text-muted-foreground', className)}
      data-presence-user={userId}
      data-presence-state={entry?.state ?? 'loading'}
      {...(announce ? { role: 'status', 'aria-live': 'polite' } : {})}
    >
      <span aria-hidden="true" className={cn('size-2 shrink-0 rounded-full', dot)} />
      <span className={compact ? 'sr-only' : 'truncate'}>{label}</span>
    </span>
  );
}
