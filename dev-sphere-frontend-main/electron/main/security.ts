import { session as electronSession, shell } from 'electron'
import { loadRuntimeConfig } from './storage'
import { logger } from './logger'

export function applySecurityPolicies(): void {
  const config = loadRuntimeConfig()

  electronSession.defaultSession.setPermissionRequestHandler((_webContents, permission, callback) => {
    const allowed = permission === 'media' || permission === 'notifications'
    callback(allowed)
  })

  electronSession.defaultSession.webRequest.onHeadersReceived((details, callback) => {
    const isDev = Boolean(process.env.ELECTRON_RENDERER_URL)
    const connectSrc = isDev
      ? `'self' ws: wss: http://localhost:* https://localhost:* ${config.httpBaseUrl} ${config.wsBaseUrl}`
      : `'self' ${config.httpBaseUrl} ${config.wsBaseUrl}`

    const csp = [
      "default-src 'self'",
      "script-src 'self'",
      "style-src 'self' 'unsafe-inline'",
      // Avatars / CDN / MinIO return absolute http(s) URLs; blob/data cover local preview.
      "img-src 'self' data: blob: http: https:",
      "font-src 'self' data:",
      `connect-src ${connectSrc}`,
      "object-src 'none'",
      "base-uri 'self'",
      "frame-ancestors 'none'"
    ].join('; ')

    const headers = {
      ...details.responseHeaders,
      'Content-Security-Policy': [csp]
    }
    callback({ responseHeaders: headers })
  })

  logger.info('Security policies applied')
}

export function openExternalSafely(url: string): void {
  try {
    const parsed = new URL(url)
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      logger.warn('Blocked non-http(s) external url')
      return
    }
    void shell.openExternal(parsed.toString())
  } catch {
    logger.warn('Blocked invalid external url')
  }
}
