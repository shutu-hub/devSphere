import { BrowserWindow, ipcMain } from 'electron'
import {
  DEFAULT_PREFERENCES,
  IPC_CHANNELS,
  createAppError,
  type AppError,
  type DownloadInput,
  type FileChooseOptions,
  type LoginInput,
  type PreferencesPatch,
  type RegisterInput,
  type RuntimeInfo,
  type RtcSignalInput,
  type SendChatInput,
  type AvatarUploadInput,
  type StagedFileInput
} from '../../shared/contracts'
import { isApiOperation } from '../../shared/operations'
import { cancelTask, chooseFiles, downloadFile, stageFile, uploadFile } from './files'
import { logger } from './logger'
import {
  invokeApi,
  sendChat,
  sendRtc,
  setRealtimePushTarget,
  startRealtime,
  stopRealtime
} from './network'
import {
  fetchCaptchaChallenge,
  getAccessToken,
  getSafeStorageFlag,
  getSessionSnapshot,
  listDesktopDevices,
  loginSession,
  logoutSession,
  onSessionChanged,
  registerAccount,
  restoreSession,
  revokeDesktopDevice,
  uploadDesktopAvatar
} from './session'
import type { SessionId } from '../../shared/contracts'
import { getMainWindow, getWindowState, onWindowState } from './window'
import { applyUiZoom, getUiZoom } from './zoom'

let preferences = { ...DEFAULT_PREFERENCES }

function assertTrustedSender(event: Electron.IpcMainInvokeEvent): BrowserWindow {
  const senderWindow = BrowserWindow.fromWebContents(event.sender)
  const mainWindow = getMainWindow()

  if (!senderWindow || !mainWindow || senderWindow.id !== mainWindow.id) {
    throw createAppError('untrusted_sender', 'Untrusted IPC sender')
  }

  if (event.senderFrame !== event.sender.mainFrame) {
    throw createAppError('untrusted_frame', 'IPC must come from the main frame')
  }

  return senderWindow
}

function toIpcError(error: unknown): AppError {
  if (error && typeof error === 'object' && 'code' in error && 'message' in error) {
    return error as AppError
  }
  return createAppError(
    'internal_error',
    error instanceof Error ? error.message : String(error),
    { retryable: false }
  )
}

function rejectIpc(error: unknown): never {
  throw new Error(JSON.stringify(toIpcError(error)))
}

export function registerIpcHandlers(): void {
  ipcMain.handle(IPC_CHANNELS.getRuntimeInfo, (event): RuntimeInfo => {
    try {
      assertTrustedSender(event)
      return {
        platform: 'electron',
        appName: 'DevSphere',
        versions: {
          electron: process.versions.electron,
          chrome: process.versions.chrome,
          node: process.versions.node
        },
        connectionStatus: getAccessToken() ? 'offline' : 'unsupported',
        safeStorageAvailable: getSafeStorageFlag()
      }
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.windowMinimize, (event) => {
    try {
      assertTrustedSender(event).minimize()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.windowToggleMaximize, (event) => {
    try {
      const win = assertTrustedSender(event)
      if (win.isMaximized()) win.unmaximize()
      else win.maximize()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.windowClose, (event) => {
    try {
      assertTrustedSender(event).close()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.windowGetState, (event) => {
    try {
      assertTrustedSender(event)
      const state = getWindowState()
      if (!state) throw createAppError('unavailable', 'Window state unavailable')
      return state
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.windowGetZoom, (event) => {
    try {
      assertTrustedSender(event)
      return getUiZoom()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.windowSetZoom, (event, factor: number) => {
    try {
      const win = assertTrustedSender(event)
      if (typeof factor !== 'number' || !Number.isFinite(factor)) {
        throw createAppError('invalid_input', 'Invalid zoom factor')
      }
      return applyUiZoom(factor, win)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionRestore, async (event) => {
    try {
      assertTrustedSender(event)
      return await restoreSession()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionLogin, async (event, input: LoginInput) => {
    try {
      assertTrustedSender(event)
      if (!input || typeof input.account !== 'string' || typeof input.password !== 'string') {
        throw createAppError('invalid_input', 'Invalid login payload', {
          operation: 'session.login'
        })
      }
      return await loginSession(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionCaptcha, async (event) => {
    try {
      assertTrustedSender(event)
      return await fetchCaptchaChallenge()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionRegister, async (event, input: RegisterInput) => {
    try {
      assertTrustedSender(event)
      if (!input || typeof input.username !== 'string' || typeof input.password !== 'string') {
        throw createAppError('invalid_input', 'Invalid register payload', {
          operation: 'session.register'
        })
      }
      return await registerAccount(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionLogout, async (event) => {
    try {
      assertTrustedSender(event)
      stopRealtime()
      return await logoutSession()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionListDevices, async (event) => {
    try {
      assertTrustedSender(event)
      return await listDesktopDevices()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionRevokeDevice, async (event, sessionId: SessionId) => {
    try {
      assertTrustedSender(event)
      if (typeof sessionId !== 'string' || !sessionId) {
        throw createAppError('invalid_input', 'Invalid sessionId', {
          operation: 'session.revokeDevice'
        })
      }
      const result = await revokeDesktopDevice(sessionId)
      if (getSessionSnapshot().status !== 'authenticated') {
        stopRealtime()
      }
      return result
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.sessionUploadAvatar, async (event, input: AvatarUploadInput) => {
    try {
      assertTrustedSender(event)
      return await uploadDesktopAvatar(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.apiInvoke, async (event, payload: unknown) => {
    try {
      assertTrustedSender(event)
      if (!payload || typeof payload !== 'object') {
        return { ok: false, error: createAppError('invalid_input', 'Invalid API payload') }
      }
      const { operation, input } = payload as { operation?: unknown; input?: unknown }
      if (!isApiOperation(operation)) {
        return {
          ok: false,
          error: createAppError('unknown_operation', 'Unknown API operation', {
            operation: String(operation)
          })
        }
      }
      if (input == null || typeof input !== 'object') {
        return {
          ok: false,
          error: createAppError('invalid_input', 'API input must be an object', {
            operation
          })
        }
      }
      try {
        const data = await invokeApi(operation, input as never)
        return { ok: true, data }
      } catch (error) {
        return { ok: false, error: toIpcError(error) }
      }
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.realtimeStart, (event) => {
    try {
      const win = assertTrustedSender(event)
      setRealtimePushTarget(win)
      startRealtime()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.realtimeStop, (event) => {
    try {
      assertTrustedSender(event)
      stopRealtime()
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.realtimeSendChat, (event, input: SendChatInput) => {
    try {
      assertTrustedSender(event)
      sendChat(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.realtimeSendRtc, (event, input: RtcSignalInput) => {
    try {
      assertTrustedSender(event)
      sendRtc(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.filesChoose, async (event, input: FileChooseOptions) => {
    try {
      assertTrustedSender(event)
      return await chooseFiles(input ?? {})
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.filesStage, async (event, input: StagedFileInput) => {
    try {
      assertTrustedSender(event)
      return await stageFile(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.filesUpload, async (event, fileToken: string) => {
    try {
      assertTrustedSender(event)
      return await uploadFile(fileToken)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.filesDownload, async (event, input: DownloadInput) => {
    try {
      assertTrustedSender(event)
      return await downloadFile(input)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.filesCancel, async (event, taskId: string) => {
    try {
      assertTrustedSender(event)
      await cancelTask(taskId)
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.preferencesGet, (event) => {
    try {
      assertTrustedSender(event)
      return { ...preferences }
    } catch (error) {
      rejectIpc(error)
    }
  })

  ipcMain.handle(IPC_CHANNELS.preferencesUpdate, (event, patch: PreferencesPatch) => {
    try {
      assertTrustedSender(event)
      preferences = { ...preferences, ...patch }
      return { ...preferences }
    } catch (error) {
      rejectIpc(error)
    }
  })

  const stopWindow = onWindowState((state) => {
    const win = getMainWindow()
    if (!win) return
    win.webContents.send(IPC_CHANNELS.windowStateChanged, state)
  })

  const stopSession = onSessionChanged((snapshot) => {
    const win = getMainWindow()
    if (!win) return
    win.webContents.send(IPC_CHANNELS.sessionChanged, snapshot)
  })

  ;(registerIpcHandlers as unknown as { _cleanup?: () => void })._cleanup = () => {
    stopWindow()
    stopSession()
    stopRealtime()
  }

  logger.info('IPC handlers registered', {
    session: getSessionSnapshot().status
  })
}

export function unregisterIpcHandlers(): void {
  const cleanup = (registerIpcHandlers as unknown as { _cleanup?: () => void })._cleanup
  cleanup?.()
  for (const channel of Object.values(IPC_CHANNELS)) {
    ipcMain.removeHandler(channel)
  }
}

export function wrapHandlerError(error: unknown): AppError {
  return toIpcError(error)
}
