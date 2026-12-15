import type {
  ApiInputMap,
  ApiOperation,
  ApiOutputMap,
  AvatarUploadInput,
  AvatarUploadResponse,
  DesktopBridge,
  DownloadInput,
  DownloadTask,
  FileChooseOptions,
  FileProgress,
  FileToken,
  CaptchaChallenge,
  LoginInput,
  LogoutResult,
  RegisterInput,
  RegisterResult,
  Preferences,
  PreferencesPatch,
  RuntimeInfo,
  RtcSignalInput,
  SelectedFile,
  SendChatInput,
  SessionSnapshot,
  StagedFileInput,
  TaskId,
  UploadedFile,
  WindowState
} from '../../shared/contracts'
import type { RealtimeEvent } from '../../shared/protocol'
import type { PlatformAdapter } from './types'

function requireBridge(): DesktopBridge {
  const bridge = window.devSphere
  if (!bridge) {
    throw new Error('Desktop bridge is unavailable')
  }
  return bridge
}

export function createDesktopAdapter(): PlatformAdapter {
  return {
    kind: 'electron',
    getRuntimeInfo(): Promise<RuntimeInfo> {
      return requireBridge().getRuntimeInfo()
    },
    window: {
      minimize(): Promise<void> {
        return requireBridge().window.minimize()
      },
      toggleMaximize(): Promise<void> {
        return requireBridge().window.toggleMaximize()
      },
      close(): Promise<void> {
        return requireBridge().window.close()
      },
      getState(): Promise<WindowState | null> {
        return requireBridge().window.getState()
      },
      onState(listener: (state: WindowState) => void): () => void {
        return requireBridge().window.onState(listener)
      }
    },
    zoom: {
      get(): Promise<number> {
        return requireBridge().window.getZoom()
      },
      set(factor: number): Promise<number> {
        return requireBridge().window.setZoom(factor)
      },
      onChanged(listener: (factor: number) => void): () => void {
        return requireBridge().window.onZoomChanged(listener)
      }
    },
    session: {
      restore(): Promise<SessionSnapshot> {
        return requireBridge().session.restore()
      },
      login(input: LoginInput): Promise<SessionSnapshot> {
        return requireBridge().session.login(input)
      },
      logout(): Promise<LogoutResult> {
        return requireBridge().session.logout()
      },
      captcha(): Promise<CaptchaChallenge> {
        return requireBridge().session.captcha()
      },
      register(input: RegisterInput): Promise<RegisterResult> {
        return requireBridge().session.register(input)
      },
      listDevices() {
        return requireBridge().session.listDevices()
      },
      revokeDevice(sessionId: string) {
        return requireBridge().session.revokeDevice(sessionId)
      },
      uploadAvatar(input: AvatarUploadInput): Promise<AvatarUploadResponse> {
        return requireBridge().session.uploadAvatar(input)
      },
      onChanged(listener: (snapshot: SessionSnapshot) => void): () => void {
        return requireBridge().session.onChanged(listener)
      }
    },
    api: {
      invoke<K extends ApiOperation>(
        operation: K,
        input: ApiInputMap[K]
      ): Promise<ApiOutputMap[K]> {
        return requireBridge().api.invoke(operation, input)
      }
    },
    realtime: {
      start(): Promise<void> {
        return requireBridge().realtime.start()
      },
      stop(): Promise<void> {
        return requireBridge().realtime.stop()
      },
      sendChat(input: SendChatInput): Promise<void> {
        return requireBridge().realtime.sendChat(input)
      },
      sendRtc(input: RtcSignalInput): Promise<void> {
        return requireBridge().realtime.sendRtc(input)
      },
      onEvent(listener: (event: RealtimeEvent) => void): () => void {
        return requireBridge().realtime.onEvent(listener)
      }
    },
    files: {
      choose(input: FileChooseOptions): Promise<SelectedFile[]> {
        return requireBridge().files.choose(input)
      },
      stage(input: StagedFileInput): Promise<SelectedFile> {
        return requireBridge().files.stage(input)
      },
      upload(fileToken: FileToken): Promise<UploadedFile> {
        return requireBridge().files.upload(fileToken)
      },
      download(input: DownloadInput): Promise<DownloadTask> {
        return requireBridge().files.download(input)
      },
      cancel(taskId: TaskId): Promise<void> {
        return requireBridge().files.cancel(taskId)
      },
      onProgress(listener: (event: FileProgress) => void): () => void {
        return requireBridge().files.onProgress(listener)
      }
    },
    preferences: {
      get(): Promise<Preferences> {
        return requireBridge().preferences.get()
      },
      update(patch: PreferencesPatch): Promise<Preferences> {
        return requireBridge().preferences.update(patch)
      }
    }
  }
}
