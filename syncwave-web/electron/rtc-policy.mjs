import { isSnowflakeId } from '../src/shared/lib/snowflake-id.ts';

export function rtcOriginsFromEnv(value) {
  if (!value) return [];
  const origins = value.split(',').map(entry => entry.trim());
  if (origins.length > 32 || new Set(origins).size !== origins.length) throw new Error('Invalid RTC origins');
  for (const origin of origins) {
    const url = new URL(origin);
    if (url.protocol !== 'wss:' || url.origin !== origin || url.pathname !== '/' || url.username || url.password) {
      throw new Error('Invalid RTC origin');
    }
  }
  return origins;
}

export function parseRtcAuthorization(value, origins, now = Date.now()) {
  if (!value || typeof value !== 'object' || typeof value.url !== 'string' || typeof value.token !== 'string' ||
      typeof value.expires_at !== 'string' || !Number.isSafeInteger(value.room_generation) ||
      value.room_generation < 1 || Object.keys(value).length !== 4 || value.token.length > 8192 ||
      !/^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/.test(value.token)) return null;
  const expires = Date.parse(value.expires_at);
  if (!Number.isFinite(expires) || expires <= now || expires > now + 35_000) return null;
  const url = URL.parse(value.url);
  if (!url || !origins.includes(url.origin) || url.href !== `${url.origin}/`) return null;
  return { url: url.href, token: value.token, expires_at: value.expires_at, room_generation: value.room_generation };
}

export function rtcAuthorizationTarget(callId) {
  if (!isSnowflakeId(callId)) throw new Error('Invalid call ID');
  return { service: 'collaboration', method: 'POST', path: `/v1/calls/${callId}/media-authorization`, queryString: '', body: undefined };
}

export function rtcGrantAllows(token, source) {
  try {
    const encoded = token.split('.')[1];
    const payload = JSON.parse(Buffer.from(encoded, 'base64url').toString('utf8'));
    if (source === 'speaker') return payload?.video?.canSubscribe === true;
    return Array.isArray(payload?.video?.canPublishSources) && payload.video.canPublishSources.includes(source);
  } catch {
    return false;
  }
}

export function isTrustedCaptureRequest(permission, details, trustedURL, mediaTypes, kind) {
  return permission === 'media' && details.isMainFrame === true &&
    details.requestingUrl?.split('#')[0] === trustedURL &&
    (kind === 'audio' || kind === 'video') && mediaTypes?.length === 1 && mediaTypes[0] === kind;
}

export function isTrustedDisplayRequest(request, trustedURL) {
  return request.userGesture === true && request.videoRequested === true && request.audioRequested === false &&
    request.frame?.url?.split('#')[0] === trustedURL;
}

export function isTrustedSpeakerRequest(details, trustedURL) {
  return details.isMainFrame === true && details.requestingUrl?.split('#')[0] === trustedURL;
}
