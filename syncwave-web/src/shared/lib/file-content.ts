import { utf8ByteLength } from './bytes.ts';
import { isSnowflakeId } from './snowflake-id.ts';

export const MESSAGE_CONTENT_TYPES = ['text/plain', 'image', 'file', 'sticker'] as const;
export type MessageContentType = (typeof MESSAGE_CONTENT_TYPES)[number];
export const FILE_MESSAGE_CONTENT_TYPES = ['image', 'file', 'sticker'] as const;
export type FileMessageContentType = (typeof FILE_MESSAGE_CONTENT_TYPES)[number];
export const RTC_CALL_SUMMARY_CONTENT_TYPE = 'rtc_call_summary';

export const SAFE_IMAGE_MIMES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'] as const;
export type SafeImageMime = (typeof SAFE_IMAGE_MIMES)[number];
export const SAFE_VIDEO_MIMES = ['video/mp4', 'video/webm'] as const;
export type SafeVideoMime = (typeof SAFE_VIDEO_MIMES)[number];

export type ParsedFileContent =
  | { ok: true; fileId: string }
  | { ok: false };

export type ParsedMessageContent =
  | { kind: 'text'; text: string }
  | { kind: 'call-summary'; text: string }
  | { kind: 'file'; contentType: FileMessageContentType; fileId: string }
  | { kind: 'malformed'; contentType: FileMessageContentType }
  | { kind: 'unsupported' };

export function isMessageContentType(value: unknown): value is MessageContentType {
  return typeof value === 'string' && (MESSAGE_CONTENT_TYPES as readonly string[]).includes(value);
}

export function isFileMessageContentType(value: unknown): value is FileMessageContentType {
  return typeof value === 'string' && (FILE_MESSAGE_CONTENT_TYPES as readonly string[]).includes(value);
}

export function isSafeImageMime(value: unknown): value is SafeImageMime {
  return typeof value === 'string' && (SAFE_IMAGE_MIMES as readonly string[]).includes(value);
}

export function isSafeVideoMime(value: unknown): value is SafeVideoMime {
  return typeof value === 'string' && (SAFE_VIDEO_MIMES as readonly string[]).includes(value);
}

export function canonicalFileContent(fileId: string): string {
  if (!isSnowflakeId(fileId)) throw new Error('Invalid file identifier');
  return JSON.stringify({ file_id: fileId });
}

// File-class content is a single-key compact JSON object. Re-serialization
// equality rejects whitespace, escaped keys/values, duplicate keys and extra
// metadata that JSON.parse would otherwise normalize away.
export function parseFileMessageContent(content: unknown): ParsedFileContent {
  if (typeof content !== 'string' || utf8ByteLength(content) > 8192) return { ok: false };
  let value: unknown;
  try {
    value = JSON.parse(content);
  } catch {
    return { ok: false };
  }
  if (!value || typeof value !== 'object' || Array.isArray(value)) return { ok: false };
  const keys = Object.keys(value);
  if (keys.length !== 1 || keys[0] !== 'file_id') return { ok: false };
  const fileId = (value as Record<string, unknown>).file_id;
  if (!isSnowflakeId(fileId)) return { ok: false };
  if (JSON.stringify({ file_id: fileId }) !== content) return { ok: false };
  return { ok: true, fileId };
}

export function parseMessageContent(contentType: string, content: string): ParsedMessageContent {
  if (contentType === 'text/plain') return { kind: 'text', text: content };
  if (contentType === RTC_CALL_SUMMARY_CONTENT_TYPE) {
    return { kind: 'call-summary', text: callSummaryText(content) };
  }
  if (!isFileMessageContentType(contentType)) return { kind: 'unsupported' };
  const parsed = parseFileMessageContent(content);
  return parsed.ok
    ? { kind: 'file', contentType, fileId: parsed.fileId }
    : { kind: 'malformed', contentType };
}

function callSummaryText(content: string): string {
  const unavailable = '通话记录无法显示';
  if (content.length > 128) return unavailable;
  let value: unknown;
  try {
    value = JSON.parse(content);
  } catch {
    return unavailable;
  }
  if (!value || typeof value !== 'object' || Array.isArray(value)) return unavailable;
  const { media_kind, outcome, duration_seconds } = value as Record<string, unknown>;
  if (JSON.stringify({ media_kind, outcome, duration_seconds }) !== content) return unavailable;
  if (media_kind !== 'audio' && media_kind !== 'video') return unavailable;
  const title = media_kind === 'audio' ? '语音通话' : '视频通话';
  if (outcome === 'connected') {
    if (typeof duration_seconds !== 'number' || !Number.isSafeInteger(duration_seconds) || duration_seconds < 0) return unavailable;
    const seconds = String(duration_seconds % 60).padStart(2, '0');
    const minutes = Math.floor(duration_seconds / 60);
    const duration = minutes >= 60
      ? `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}:${seconds}`
      : `${String(minutes).padStart(2, '0')}:${seconds}`;
    return `${title} ${duration}`;
  }
  if (duration_seconds !== null) return unavailable;
  switch (outcome) {
    case 'missed': return `${title}未接听`;
    case 'declined': return `${title}已拒绝`;
    case 'cancelled': return `${title}已取消`;
    case 'unconnected': return `${title}未接通`;
    default: return unavailable;
  }
}

export function messagePreviewForContent(contentType: string, content: string, recalled: boolean): string {
  if (recalled) return '消息已撤回';
  if (contentType === 'text/plain') return content;
  if (contentType === RTC_CALL_SUMMARY_CONTENT_TYPE) return callSummaryText(content);
  if (contentType === 'image') return '[图片]';
  if (contentType === 'file') return '[文件]';
  if (contentType === 'sticker') return '[表情]';
  return '暂不支持的消息';
}
