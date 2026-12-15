import { BrowserWindow } from 'electron'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import type { WindowState } from '../../shared/contracts'
import { serializeWindowBounds } from '../../shared/codec'
import { isAllowedNavigation } from './navigation'
import { openExternalSafely } from './security'
import { loadWindowBounds, saveWindowBounds } from './storage'
import { applyStoredUiZoom } from './zoom'

const mainDir = dirname(fileURLToPath(import.meta.url))
const rendererDir = join(mainDir, '../renderer')

let mainWindow: BrowserWindow | null = null
const stateListeners = new Set<(state: WindowState) => void>()
let saveTimer: NodeJS.Timeout | null = null

export function getMainWindow(): BrowserWindow | null {
  return mainWindow
}

export function getMainWindowSafe(): BrowserWindow | null {
  if (!mainWindow || mainWindow.isDestroyed()) return null
  return mainWindow
}

export function getWindowState(win = mainWindow): WindowState | null {
  if (!win || win.isDestroyed()) return null
  const bounds = win.getBounds()
  return {
    isMaximized: win.isMaximized(),
    isMinimized: win.isMinimized(),
    isFullScreen: win.isFullScreen(),
    bounds: {
      x: bounds.x,
      y: bounds.y,
      width: bounds.width,
      height: bounds.height
    }
  }
}

function emitWindowState(): void {
  const state = getWindowState()
  if (!state) return
  for (const listener of stateListeners) listener(state)
}

function scheduleSaveBounds(win: BrowserWindow): void {
  if (saveTimer) clearTimeout(saveTimer)
  saveTimer = setTimeout(() => {
    if (win.isDestroyed()) return
    const bounds = win.isMaximized() ? win.getNormalBounds() : win.getBounds()
    saveWindowBounds(
      serializeWindowBounds({
        ...bounds,
        isMaximized: win.isMaximized()
      })
    )
  }, 250)
}

export function onWindowState(listener: (state: WindowState) => void): () => void {
  stateListeners.add(listener)
  return () => stateListeners.delete(listener)
}

export function isWindowNavigationAllowed(url: string): boolean {
  return isAllowedNavigation(url, {
    rendererDir,
    devBaseUrl: process.env.ELECTRON_RENDERER_URL
  })
}

export async function createMainWindow(): Promise<BrowserWindow> {
  const saved = loadWindowBounds()

  mainWindow = new BrowserWindow({
    // Compact IM-style floating window (WeChat-like) instead of a full-screen app.
    width: saved?.width ?? 1020,
    height: saved?.height ?? 680,
    x: saved?.x,
    y: saved?.y,
    minWidth: 900,
    minHeight: 600,
    show: false,
    frame: false,
    autoHideMenuBar: true,
    webPreferences: {
      preload: join(mainDir, '../preload/index.cjs'),
      nodeIntegration: false,
      contextIsolation: true,
      sandbox: true,
      webSecurity: true
    }
  })

  if (saved?.isMaximized) {
    mainWindow.maximize()
  }

  mainWindow.on('ready-to-show', () => {
    mainWindow?.show()
    emitWindowState()
  })

  mainWindow.webContents.setWindowOpenHandler((details) => {
    openExternalSafely(details.url)
    return { action: 'deny' }
  })

  mainWindow.webContents.on('will-navigate', (event, url) => {
    if (isWindowNavigationAllowed(url)) return
    event.preventDefault()
    if (url.startsWith('http://') || url.startsWith('https://')) {
      openExternalSafely(url)
    }
  })

  const track = (): void => {
    emitWindowState()
    if (mainWindow) scheduleSaveBounds(mainWindow)
  }

  mainWindow.on('maximize', track)
  mainWindow.on('unmaximize', track)
  mainWindow.on('minimize', track)
  mainWindow.on('restore', track)
  mainWindow.on('resize', track)
  mainWindow.on('move', track)

  mainWindow.on('closed', () => {
    if (saveTimer) clearTimeout(saveTimer)
    mainWindow = null
  })

  if (process.env.ELECTRON_RENDERER_URL) {
    const base = process.env.ELECTRON_RENDERER_URL.replace(/\/$/, '')
    await mainWindow.loadURL(`${base}/desktop.html`)
  } else {
    await mainWindow.loadFile(join(rendererDir, 'desktop.html'))
  }

  // Per-origin zoom: re-apply the persisted factor now that the page has a host.
  applyStoredUiZoom(mainWindow)

  return mainWindow
}
