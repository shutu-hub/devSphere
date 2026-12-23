import { boundedJsonRequest } from './http-policy.mjs';
import { isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';

// One fixed auth operation = one HTTP request. No redirects, retries, unbounded
// response buffers, or caller-selected endpoints/paths.
export function identityRequest(endpoint, method, path, token, body, signal, deadlineMs = 10000) {
  return boundedJsonRequest(endpoint, method, path, token, body, signal, { deadlineMs, maxResponseBytes: 65536 });
}

export function authError(status, text) {
  try {
    const parsed = JSON.parse(text);
    const error = parsed?.error;
    if (error && typeof error.code === 'string' && typeof error.message === 'string') {
      return {
        code: error.code,
        message: error.message,
        ...(typeof error.request_id === 'string' ? { request_id: error.request_id } : {}),
        status,
      };
    }
  } catch {
    // Controlled fallback below; never surface raw server text.
  }
  return {
    code: status >= 500 ? 'dependency_unavailable' : 'http_error',
    message: status >= 500 ? '身份服务暂时不可用。' : '身份服务返回了非预期响应。',
    status,
  };
}

export function transportError(reason) {
  if (reason === 'timeout') {
    return { code: 'timeout', message: '身份服务请求超时。', status: 0 };
  }
  if (reason === 'cancelled') {
    return { code: 'cancelled', message: '请求已取消。', status: 0 };
  }
  return { code: 'network_error', message: '无法连接身份服务，请确认后端已启动。', status: 0 };
}

export function isAuthUser(value) {
  return Boolean(value && typeof value === 'object' && isSnowflakeId(value.id) &&
    typeof value.username === 'string' && typeof value.display_name === 'string' &&
    typeof value.bio === 'string' && (value.avatar_url === null || typeof value.avatar_url === 'string') &&
    typeof value.created_at === 'string' && typeof value.updated_at === 'string');
}

export function isTokenResponse(value) {
  return Boolean(value && typeof value === 'object' && typeof value.access_token === 'string' &&
    typeof value.refresh_token === 'string' && value.token_type === 'Bearer' &&
    typeof value.access_expires_at === 'string' && typeof value.refresh_expires_at === 'string' &&
    typeof value.expires_in === 'number');
}
