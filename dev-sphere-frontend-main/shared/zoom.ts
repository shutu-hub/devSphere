/**
 * Global desktop UI zoom (Electron page zoom, not a CSS transform).
 *
 * Shared by the main process (authoritative value + persistence), the preload
 * bridge and the renderer (settings UI). Keep the numbers in one place so the
 * menu accelerators, the IPC handler and the settings row never disagree.
 */

export const UI_ZOOM_MIN = 0.7
export const UI_ZOOM_MAX = 1.3
export const UI_ZOOM_STEP = 0.05
/**
 * 100%: the window itself is compact (see createMainWindow), so the content
 * stays at native text size like a normal desktop IM client.
 */
export const UI_ZOOM_DEFAULT = 1

export function clampUiZoom(value: number): number {
  if (!Number.isFinite(value)) return UI_ZOOM_DEFAULT
  const clamped = Math.min(UI_ZOOM_MAX, Math.max(UI_ZOOM_MIN, value))
  return Math.round(clamped * 100) / 100
}

export function formatUiZoom(value: number): string {
  return `${Math.round(clampUiZoom(value) * 100)}%`
}
