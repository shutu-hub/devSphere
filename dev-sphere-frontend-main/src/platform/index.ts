import { createDesktopAdapter } from './desktop'
import { createFixtureAdapter } from './fixture'
import type { PlatformAdapter } from './types'
import { createWebAdapter } from './web'

export type { PlatformAdapter } from './types'

export function resolvePlatformKind(): 'electron' | 'web' | 'fixture' {
  const forced = import.meta.env.VITE_DESKTOP_PLATFORM
  if (forced === 'fixture' || forced === 'web' || forced === 'electron') {
    return forced
  }
  if (typeof window !== 'undefined' && window.devSphere) {
    return 'electron'
  }
  return 'web'
}

let platform: PlatformAdapter | null = null

export function getPlatform(): PlatformAdapter {
  if (!platform) {
    const kind = resolvePlatformKind()
    if (kind === 'electron') platform = createDesktopAdapter()
    else if (kind === 'fixture') platform = createFixtureAdapter()
    else platform = createWebAdapter()
  }
  return platform
}

export function resetPlatformForTests(): void {
  platform = null
}

export function setPlatformForTests(adapter: PlatformAdapter): void {
  platform = adapter
}
