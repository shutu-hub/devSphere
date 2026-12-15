import { isAbsolute, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

/** Dev: same origin as Vite. Prod: only files under rendererDir. */
export function isAllowedNavigation(
  url: string,
  options: { rendererDir: string; devBaseUrl?: string }
): boolean {
  try {
    const target = new URL(url)
    const devBase = options.devBaseUrl
    if (devBase) {
      return target.origin === new URL(devBase).origin
    }
    if (target.protocol !== 'file:') return false
    const filePath = fileURLToPath(target)
    const rel = relative(options.rendererDir, filePath)
    return rel !== '' && !rel.startsWith('..') && !isAbsolute(rel)
  } catch {
    return false
  }
}
