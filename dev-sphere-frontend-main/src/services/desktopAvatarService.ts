import {
  AVATAR_ACCEPT_MIME,
  AVATAR_MAX_BYTES,
  createAppError,
  toErrorMessage,
  type AvatarUploadResponse
} from '../../shared/contracts'
import { getPlatform } from '../platform'
import { useSessionStore } from '../stores/sessionStore'

const EXT_MIME: Record<string, string> = {
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  png: 'image/png',
  webp: 'image/webp'
}

async function readFileBytes(file: File): Promise<ArrayBuffer> {
  const raw =
    typeof file.arrayBuffer === 'function'
      ? await file.arrayBuffer()
      : await new Response(file).arrayBuffer()
  // Normalize Node/jsdom Buffer-backed views into a detached ArrayBuffer.
  const copy = new Uint8Array(raw.byteLength)
  copy.set(new Uint8Array(raw))
  return copy.buffer
}

export function resolveAvatarMime(file: File): string {
  const direct = (file.type || '').trim().toLowerCase()
  if ((AVATAR_ACCEPT_MIME as readonly string[]).includes(direct)) return direct
  const ext = file.name.includes('.') ? file.name.split('.').pop()?.toLowerCase() : ''
  return (ext && EXT_MIME[ext]) || direct
}

/** Client-side guard for instant feedback; server errors still surface separately. */
export function validateAvatarFile(file: File | null | undefined): void {
  if (!file) {
    throw createAppError('FILE_EMPTY', '请选择要上传的图片', {
      operation: 'session.uploadAvatar',
      status: 400
    })
  }
  if (file.size <= 0) {
    throw createAppError('FILE_EMPTY', '文件为空，请重新选择图片', {
      operation: 'session.uploadAvatar',
      status: 400
    })
  }
  if (file.size > AVATAR_MAX_BYTES) {
    throw createAppError('FILE_TOO_LARGE', '图片不能超过 5MB', {
      operation: 'session.uploadAvatar',
      status: 413
    })
  }
  const mime = resolveAvatarMime(file)
  if (!(AVATAR_ACCEPT_MIME as readonly string[]).includes(mime)) {
    throw createAppError('UNSUPPORTED_MEDIA_TYPE', '仅支持 JPEG、PNG、WebP 图片', {
      operation: 'session.uploadAvatar',
      status: 415
    })
  }
}

export function avatarUploadErrorMessage(error: unknown, fallback = '头像上传失败'): string {
  if (error && typeof error === 'object' && 'code' in error) {
    const code = String((error as { code?: unknown }).code || '')
    const mapped = mapAvatarCode(code)
    if (mapped) return mapped
  }
  return toErrorMessage(error, fallback)
}

function mapAvatarCode(code: string): string | null {
  switch (code) {
    case 'FILE_EMPTY':
      return '文件为空，请重新选择图片'
    case 'UNSUPPORTED_MEDIA_TYPE':
      return '仅支持 JPEG、PNG、WebP 图片'
    case 'FILE_TOO_LARGE':
      return '图片不能超过 5MB'
    case 'IMAGE_DECODE_FAILED':
      return '图片损坏或无法解析，请更换文件'
    case 'IMAGE_DIMENSIONS_EXCEEDED':
      return '图片尺寸过大，请压缩后重试'
    case 'ANIMATED_IMAGE_REJECTED':
      return '不支持动态图片，请上传静态图'
    case 'VALIDATION_FAILED':
      return '图片未通过校验，请更换后重试'
    case 'USER_NOT_FOUND':
      return '用户不存在或资料不可用'
    case 'STORAGE_UNAVAILABLE':
      return '存储服务暂不可用，请稍后重试'
    case 'AVATAR_UPDATE_FAILED':
      return '头像已上传但资料保存失败，请稍后重试'
    case 'SERVICE_UNAVAILABLE':
      return '服务暂不可用，请稍后重试'
    case 'AUTH_REQUIRED':
    case 'SESSION_EXPIRED':
    case 'SESSION_REVOKED':
    case 'unauthorized':
      return '登录已失效，请重新登录'
    case 'network_error':
      return '网络异常，头像上传失败'
    case 'stale_session':
    case 'user_mismatch':
      return '账号已切换，头像未应用到当前用户'
    default:
      return null
  }
}

/**
 * Upload current-user avatar via desktop-only API.
 * Electron: main process holds Bearer token and POSTs multipart `file`.
 * Fixture: simulates success and updates session snapshot.
 * Does not call generic OSS upload or full profile update.
 */
export async function uploadMyAvatar(file: File): Promise<AvatarUploadResponse> {
  validateAvatarFile(file)
  const platform = getPlatform()
  const upload = platform.session.uploadAvatar
  if (!upload) {
    throw createAppError('unsupported', '当前平台不支持头像上传', {
      operation: 'session.uploadAvatar',
      retryable: false
    })
  }

  const session = useSessionStore()
  const expectedGeneration = session.generation
  const expectedUserId = session.snapshot.user?.id
  const mime = resolveAvatarMime(file)
  const bytes = await readFileBytes(file)

  const result = await upload({
    name: file.name || 'avatar',
    mime,
    size: file.size,
    bytes
  })

  if (!result?.headUrl?.trim()) {
    throw createAppError('protocol_error', '头像上传成功但响应缺少有效 headUrl', {
      operation: 'session.uploadAvatar',
      retryable: false
    })
  }

  // Ignore late success after logout / account switch in the renderer.
  if (expectedGeneration !== session.generation) {
    throw createAppError('stale_session', '账号已切换，头像未应用到当前用户', {
      operation: 'session.uploadAvatar',
      retryable: false
    })
  }
  if (expectedUserId && result.userId && result.userId !== expectedUserId) {
    throw createAppError('user_mismatch', '账号已切换，头像未应用到当前用户', {
      operation: 'session.uploadAvatar',
      retryable: false
    })
  }

  // Electron/fixture already emit session.onChanged; keep a local patch if listeners lag.
  if (session.snapshot.user && result.user) {
    if (session.snapshot.user.id === result.user.id) {
      session.snapshot.user = {
        ...session.snapshot.user,
        avatarUrl: result.headUrl,
        displayName: result.user.displayName || session.snapshot.user.displayName
      }
    }
  }

  return result
}
