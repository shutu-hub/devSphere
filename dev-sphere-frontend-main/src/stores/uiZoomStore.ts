import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import { clampUiZoom, UI_ZOOM_DEFAULT, UI_ZOOM_STEP } from '../../shared/zoom'
import { getPlatform } from '../platform'

const STORAGE_KEY = 'devsphere-ui-zoom'

function readStoredZoom(): number | null {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    const parsed = Number(raw)
    return Number.isFinite(parsed) ? parsed : null
  } catch {
    return null
  }
}

function writeStoredZoom(value: number): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, String(value))
  } catch {
    // Private mode / disabled storage: the in-memory value still applies.
  }
}

/** Browser preview has no native page zoom; CSS zoom keeps it close to Electron. */
function applyCssZoom(value: number): void {
  if (typeof document === 'undefined') return
  document.documentElement.style.zoom = value === 1 ? '' : String(value)
}

type ZoomShortcut = 'in' | 'out' | 'reset'

/**
 * Ctrl/Cmd + = / - / 0. Handled in the renderer because Windows frameless
 * windows do not reliably dispatch native menu accelerators, and the browser
 * preview has no menu at all.
 */
export function matchZoomShortcut(event: KeyboardEvent): ZoomShortcut | null {
  if (!(event.ctrlKey || event.metaKey) || event.altKey) return null
  const code = event.code ?? ''
  if (code === 'Equal' || code === 'NumpadAdd' || event.key === '=' || event.key === '+') {
    return 'in'
  }
  if (code === 'Minus' || code === 'NumpadSubtract' || event.key === '-' || event.key === '_') {
    return 'out'
  }
  if (code === 'Digit0' || code === 'Numpad0' || event.key === '0') return 'reset'
  return null
}

/**
 * Global UI zoom. Electron owns the real page zoom (persisted in the main
 * process, so it survives restarts and menu shortcuts); browser preview falls
 * back to CSS zoom plus localStorage.
 */
export const useUiZoomStore = defineStore('desktop-ui-zoom', () => {
  const factor = ref(UI_ZOOM_DEFAULT)
  const label = computed(() => `${Math.round(factor.value * 100)}%`)
  let stopBridge: (() => void) | null = null
  let stopKeys: (() => void) | null = null

  async function init(): Promise<void> {
    if (typeof window !== 'undefined' && !stopKeys) {
      window.addEventListener('keydown', onKeydown)
      stopKeys = () => window.removeEventListener('keydown', onKeydown)
    }

    const bridge = getPlatform().zoom
    if (bridge) {
      try {
        factor.value = clampUiZoom(await bridge.get())
        stopBridge = bridge.onChanged((next) => {
          factor.value = clampUiZoom(next)
        })
        return
      } catch {
        // Fall back to the CSS path below.
      }
    }

    factor.value = clampUiZoom(readStoredZoom() ?? UI_ZOOM_DEFAULT)
    applyCssZoom(factor.value)
  }

  async function set(next: number): Promise<void> {
    const value = clampUiZoom(next)
    factor.value = value
    writeStoredZoom(value)

    const bridge = getPlatform().zoom
    if (bridge) {
      try {
        factor.value = clampUiZoom(await bridge.set(value))
        return
      } catch {
        // Fall back to the CSS path below.
      }
    }

    applyCssZoom(value)
  }

  function zoomIn(): Promise<void> {
    return set(factor.value + UI_ZOOM_STEP)
  }

  function zoomOut(): Promise<void> {
    return set(factor.value - UI_ZOOM_STEP)
  }

  function reset(): Promise<void> {
    return set(UI_ZOOM_DEFAULT)
  }

  function onKeydown(event: KeyboardEvent): void {
    const shortcut = matchZoomShortcut(event)
    if (!shortcut) return
    event.preventDefault()
    if (shortcut === 'in') void zoomIn()
    else if (shortcut === 'out') void zoomOut()
    else void reset()
  }

  function dispose(): void {
    stopBridge?.()
    stopBridge = null
    stopKeys?.()
    stopKeys = null
  }

  return { factor, label, init, set, zoomIn, zoomOut, reset, dispose }
})
