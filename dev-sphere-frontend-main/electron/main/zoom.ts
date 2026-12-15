import { BrowserWindow } from 'electron'
import { IPC_CHANNELS } from '../../shared/contracts'
import { clampUiZoom, UI_ZOOM_DEFAULT, UI_ZOOM_STEP } from '../../shared/zoom'
import { logger } from './logger'
import { loadUiZoom, saveUiZoom } from './storage'

/**
 * Global UI zoom lives in the main process so every surface (menu accelerators,
 * settings UI, restart) agrees on one value. It uses real page zoom
 * (`webContents.setZoomFactor`), so viewport units such as `100dvh` keep working
 * instead of being scaled by a CSS transform.
 */
let currentZoom: number | null = null

function targetWindow(): BrowserWindow | null {
  const focused = BrowserWindow.getFocusedWindow()
  if (focused && !focused.isDestroyed()) return focused
  return BrowserWindow.getAllWindows().find((win) => !win.isDestroyed()) ?? null
}

export function getUiZoom(): number {
  if (currentZoom == null) currentZoom = loadUiZoom()
  return currentZoom
}

/** Applies the zoom factor and tells the renderer about the clamped value. */
export function applyUiZoom(
  factor: number,
  win: BrowserWindow | null = targetWindow(),
  persist = true
): number {
  const next = clampUiZoom(factor)
  currentZoom = next

  if (win && !win.isDestroyed()) {
    win.webContents.setZoomFactor(next)
    win.webContents.send(IPC_CHANNELS.windowZoomChanged, next)
  }

  if (persist) saveUiZoom(next)
  return next
}

export function nudgeUiZoom(delta: number): number {
  return applyUiZoom(getUiZoom() + delta)
}

export function zoomInUi(): number {
  return nudgeUiZoom(UI_ZOOM_STEP)
}

export function zoomOutUi(): number {
  return nudgeUiZoom(-UI_ZOOM_STEP)
}

export function resetUiZoom(): number {
  return applyUiZoom(UI_ZOOM_DEFAULT)
}

/** Re-applies the persisted factor once the window has its first real origin. */
export function applyStoredUiZoom(win: BrowserWindow): void {
  const factor = applyUiZoom(getUiZoom(), win, false)
  logger.info('Applied UI zoom', { factor })
}
