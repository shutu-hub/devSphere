import { app, BrowserWindow } from 'electron'
import { mkdirSync } from 'node:fs'
import { registerIpcHandlers, unregisterIpcHandlers } from './ipc'
import { logger } from './logger'
import { installAppMenu } from './menu'
import { registerAppProtocol } from './protocol'
import { applySecurityPolicies } from './security'
import { loadRuntimeConfig } from './storage'
import { createMainWindow } from './window'

/** Must run before ready — separate profile for dual-account acceptance. */
const profileUserData = process.env.DEVSPHERE_USER_DATA?.trim()
if (profileUserData) {
  mkdirSync(profileUserData, { recursive: true })
  app.setPath('userData', profileUserData)
}

registerAppProtocol()

const allowMulti = process.env.DEVSPHERE_ALLOW_MULTI === '1'
const gotLock = allowMulti ? true : app.requestSingleInstanceLock()

if (!gotLock) {
  app.quit()
} else {
  if (!allowMulti) {
    app.on('second-instance', () => {
      const windows = BrowserWindow.getAllWindows()
      const win = windows[0]
      if (win) {
        if (win.isMinimized()) win.restore()
        win.focus()
      }
    })
  }

  app.whenReady().then(async () => {
    const runtime = loadRuntimeConfig()
    logger.info('App ready', {
      httpBaseUrl: runtime.httpBaseUrl,
      wsBaseUrl: runtime.wsBaseUrl
    })
    applySecurityPolicies()
    registerIpcHandlers()
    installAppMenu()
    await createMainWindow()

    app.on('activate', async () => {
      if (BrowserWindow.getAllWindows().length === 0) {
        await createMainWindow()
      }
    })
  })

  app.on('window-all-closed', () => {
    unregisterIpcHandlers()
    if (process.platform !== 'darwin') {
      app.quit()
    }
  })

  app.on('before-quit', () => {
    unregisterIpcHandlers()
  })
}
