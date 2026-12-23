import type { CommentThreadView, MomentLikePreviewView, MomentView } from '../../shared/api/moments-types.ts';

export function patchMomentInData<T>(
  data: T,
  momentId: string,
  update: (moment: MomentView) => MomentView,
): T {
  if (!data || typeof data !== 'object') return data;
  const record = data as Record<string, unknown>;
  if (Array.isArray(record.pages)) {
    let changed = false;
    const pages = record.pages.map(page => {
      const next = patchMomentInData(page, momentId, update);
      if (next !== page) changed = true;
      return next;
    });
    return changed ? ({ ...record, pages } as T) : data;
  }
  if (Array.isArray(record.items)) {
    let changed = false;
    const items = (record.items as unknown[]).map(item => {
      const next = patchMomentInData(item, momentId, update);
      if (next !== item) changed = true;
      return next;
    });
    return changed ? ({ ...record, items } as T) : data;
  }
  if (record.id === momentId && typeof record.like_count === 'number' && Array.isArray(record.media)) {
    return update(data as unknown as MomentView) as unknown as T;
  }
  return data;
}

export function flattenPageItems<T extends { id: string }>(
  pages: readonly { items: T[] }[] | undefined,
): T[] {
  const seen = new Set<string>();
  const result: T[] = [];
  for (const page of pages ?? []) {
    for (const item of page.items) {
      if (seen.has(item.id)) continue;
      seen.add(item.id);
      result.push(item);
    }
  }
  return result;
}

export function flattenCommentThreads(
  pages: readonly { items: CommentThreadView[] }[] | undefined,
): CommentThreadView[] {
  const seen = new Set<string>();
  const result: CommentThreadView[] = [];
  for (const page of pages ?? []) {
    for (const thread of page.items) {
      if (seen.has(thread.comment.id)) continue;
      seen.add(thread.comment.id);
      result.push(thread);
    }
  }
  return result;
}

export function flattenLikeUsers(
  pages: readonly { items: MomentLikePreviewView[] }[] | undefined,
): MomentLikePreviewView[] {
  const seen = new Set<string>();
  const result: MomentLikePreviewView[] = [];
  for (const page of pages ?? []) {
    for (const item of page.items) {
      if (seen.has(item.user_id)) continue;
      seen.add(item.user_id);
      result.push(item);
    }
  }
  return result;
}

const VISIBILITY_TEXT = {
  friends: '朋友可见',
  private: '仅自己',
  selected: '部分可见',
  excluded: '不给谁看',
} as const;

export function visibilityText(visibility: MomentView['visibility']): string {
  return VISIBILITY_TEXT[visibility];
}

export function momentTimeText(value: string): string {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '';
  return new Intl.DateTimeFormat('zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
}

const relativeTime = new Intl.RelativeTimeFormat('zh-CN', { numeric: 'always' });

export function momentTimelineTimeText(value: string): string {
  const minutes = Math.floor((Date.now() - Date.parse(value)) / 60_000);
  if (!Number.isFinite(minutes) || minutes >= 24 * 60 || minutes < 0) return momentTimeText(value);
  if (minutes === 0) return '刚刚';
  return minutes < 60
    ? relativeTime.format(-minutes, 'minute')
    : relativeTime.format(-Math.floor(minutes / 60), 'hour');
}
