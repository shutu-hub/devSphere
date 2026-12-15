import type { DesktopBridge } from '../../shared/contracts'

declare global {
  interface Window {
    devSphere?: DesktopBridge
  }
}

export {}
