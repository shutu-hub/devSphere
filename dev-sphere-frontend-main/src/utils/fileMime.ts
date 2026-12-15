const IMAGE_MIME_BY_EXT: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  svg: 'image/svg+xml',
  bmp: 'image/bmp',
  avif: 'image/avif',
  heic: 'image/heic',
  heif: 'image/heif',
  ico: 'image/x-icon'
}

const GENERIC_MIME = new Set([
  '',
  'application/octet-stream',
  'application/unknown',
  'binary/octet-stream'
])

/**
 * Electron's picker currently reports every file as octet-stream. Infer the
 * image mime from the file name so image messages still work until the main
 * process passes a real type.
 */
export function inferMime(name: string, mime?: string): string {
  const normalized = (mime ?? '').trim().toLowerCase()
  if (normalized && !GENERIC_MIME.has(normalized)) return normalized
  const ext = name.split('.').pop()?.toLowerCase() ?? ''
  return IMAGE_MIME_BY_EXT[ext] ?? (normalized || 'application/octet-stream')
}

export function isImageName(name: string, mime?: string): boolean {
  return inferMime(name, mime).startsWith('image/')
}
