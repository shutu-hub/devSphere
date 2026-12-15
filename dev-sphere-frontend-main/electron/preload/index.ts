import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron'
import {
  IPC_CHANNELS,
  type ApiInputMap,
  type ApiOperation,
  type ApiOutputMap,
  type AvatarUploadInput,
  type AvatarUploadResponse,
  type DesktopBridge,
  type DownloadInput,
  type DownloadTask,
  type FileChooseOptions,
  type FileProgress,
  type FileToken,
  type CaptchaChallenge,
  type DesktopDeviceSession,
  type LoginInput,
  type LogoutResult,
  type RegisterInput,
  type RegisterResult,
  type SessionId,
  type Preferences,
  type PreferencesPatch,
  type RuntimeInfo,
  type RtcSignalInput,
  type SelectedFile,
  type SendChatInput,
  type SessionSnapshot,
  type StagedFileInput,
  type TaskId,
  type UploadedFile,
  type WindowState
} from '../../shared/contracts'
import type { RealtimeEvent } from '../../shared/protocol'
import type { InvokeResult } from '../../shared/operations'

function subscribe<T>(channel: string, listener: (payload: T) => void): () => void {
  const handler = (_event: IpcRendererEvent, payload: T): void => {
    listener(payload)
  }
  ipcRenderer.on(channel, handler)
  return () => {
    ipcRenderer.removeListener(channel, handler)
  }
}

const bridge: DesktopBridge = {
  getRuntimeInfo(): Promise<RuntimeInfo> {
    return ipcRenderer.invoke(IPC_CHANNELS.getRuntimeInfo)
  },
  window: {
    minimize(): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.windowMinimize)
    },
    toggleMaximize(): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.windowToggleMaximize)
    },
    close(): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.windowClose)
    },
    getState(): Promise<WindowState> {
      return ipcRenderer.invoke(IPC_CHANNELS.windowGetState)
    },
    onState(listener: (state: WindowState) => void): () => void {
      return subscribe(IPC_CHANNELS.windowStateChanged, listener)
    },
    getZoom(): Promise<number> {
      return ipcRenderer.invoke(IPC_CHANNELS.windowGetZoom)
    },
    setZoom(factor: number): Promise<number> {
      return ipcRenderer.invoke(IPC_CHANNELS.windowSetZoom, factor)
    },
    onZoomChanged(listener: (factor: number) => void): () => void {
      return subscribe(IPC_CHANNELS.windowZoomChanged, listener)
    }
  },
  session: {
    restore(): Promise<SessionSnapshot> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionRestore)
    },
    login(input: LoginInput): Promise<SessionSnapshot> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionLogin, input)
    },
    logout(): Promise<LogoutResult> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionLogout)
    },
    captcha(): Promise<CaptchaChallenge> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionCaptcha)
    },
    register(input: RegisterInput): Promise<RegisterResult> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionRegister, input)
    },
    listDevices(): Promise<DesktopDeviceSession[]> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionListDevices)
    },
    revokeDevice(sessionId: SessionId): Promise<{ ok: true }> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionRevokeDevice, sessionId)
    },
    uploadAvatar(input: AvatarUploadInput): Promise<AvatarUploadResponse> {
      return ipcRenderer.invoke(IPC_CHANNELS.sessionUploadAvatar, input)
    },
    onChanged(listener: (snapshot: SessionSnapshot) => void): () => void {
      return subscribe(IPC_CHANNELS.sessionChanged, listener)
    }
  },
  api: {
    async invoke<K extends ApiOperation>(
      operation: K,
      input: ApiInputMap[K]
    ): Promise<ApiOutputMap[K]> {
      const result = (await ipcRenderer.invoke(IPC_CHANNELS.apiInvoke, {
        operation,
        input
      })) as InvokeResult<K>
      if (!result.ok) {
        throw result.error
      }
      return result.data
    }
  },
  realtime: {
    start(): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.realtimeStart)
    },
    stop(): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.realtimeStop)
    },
    sendChat(input: SendChatInput): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.realtimeSendChat, input)
    },
    sendRtc(input: RtcSignalInput): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.realtimeSendRtc, input)
    },
    onEvent(listener: (event: RealtimeEvent) => void): () => void {
      return subscribe(IPC_CHANNELS.realtimeEvent, listener)
    }
  },
  files: {
    choose(input: FileChooseOptions): Promise<SelectedFile[]> {
      return ipcRenderer.invoke(IPC_CHANNELS.filesChoose, input)
    },
    stage(input: StagedFileInput): Promise<SelectedFile> {
      return ipcRenderer.invoke(IPC_CHANNELS.filesStage, input)
    },
    upload(fileToken: FileToken): Promise<UploadedFile> {
      return ipcRenderer.invoke(IPC_CHANNELS.filesUpload, fileToken)
    },
    download(input: DownloadInput): Promise<DownloadTask> {
      return ipcRenderer.invoke(IPC_CHANNELS.filesDownload, input)
    },
    cancel(taskId: TaskId): Promise<void> {
      return ipcRenderer.invoke(IPC_CHANNELS.filesCancel, taskId)
    },
    onProgress(listener: (event: FileProgress) => void): () => void {
      return subscribe(IPC_CHANNELS.filesProgress, listener)
    }
  },
  preferences: {
    get(): Promise<Preferences> {
      return ipcRenderer.invoke(IPC_CHANNELS.preferencesGet)
    },
    update(patch: PreferencesPatch): Promise<Preferences> {
      return ipcRenderer.invoke(IPC_CHANNELS.preferencesUpdate, patch)
    }
  }
}

contextBridge.exposeInMainWorld('devSphere', bridge)
