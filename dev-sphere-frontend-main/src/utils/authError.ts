import type { AppError } from '../../shared/contracts'

/** User-facing Chinese messages; never expose IPC wrappers, stacks, or service URLs. */
export function formatAuthError(err: unknown, fallback = '操作失败，请稍后重试'): string {
  const appErr = extractAppError(err)
  if (appErr) {
    if (appErr.code === 'unauthorized') return sanitize(appErr.message) || '用户名或密码错误'
    if (appErr.code === 'captcha_invalid') return sanitize(appErr.message) || '图形验证码错误或已过期'
    if (appErr.code === 'invalid_input') return sanitize(appErr.message) || '请完善表单信息'
    if (appErr.code === 'conflict') return sanitize(appErr.message) || '该用户名已被注册'
    if (appErr.code === 'unavailable') return sanitize(appErr.message) || '服务暂时不可用，请稍后重试'
    if (appErr.code === 'invalid_response') {
      return sanitize(appErr.message) || '无法完成登录，请稍后重试'
    }
    if (appErr.code === 'unsupported') return sanitize(appErr.message) || '当前环境不支持此操作'
    const cleaned = sanitize(appErr.message)
    if (cleaned) return cleaned
  }
  if (err instanceof Error) {
    const cleaned = sanitize(err.message)
    if (cleaned) return cleaned
  }
  return fallback
}

function extractAppError(err: unknown): AppError | null {
  if (err && typeof err === 'object' && 'code' in err && 'message' in err) {
    const value = err as AppError
    const nested = typeof value.message === 'string' ? tryParseJsonError(value.message) : null
    return nested ?? value
  }
  if (err instanceof Error) {
    return tryParseJsonError(err.message)
  }
  return null
}

function tryParseJsonError(text: string): AppError | null {
  try {
    const direct = JSON.parse(text) as AppError
    if (direct?.code && direct?.message) return direct
  } catch {
    // fall through
  }
  const match = text.match(/\{[\s\S]*\}/)
  if (!match) return null
  try {
    const nested = JSON.parse(match[0]) as AppError
    if (nested?.code && nested?.message) return nested
  } catch {
    return null
  }
  return null
}

function sanitize(message: string | undefined): string {
  if (!message) return ''
  if (
    message.includes('Error invoking remote method') ||
    message.includes('at ') ||
    /https?:\/\//i.test(message) ||
    /127\.0\.0\.1|localhost/i.test(message) ||
    /token|Bearer|refresh/i.test(message)
  ) {
    return ''
  }
  return message.trim()
}
