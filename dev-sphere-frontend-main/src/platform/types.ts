import type {
  ApiInputMap,
  ApiOperation,
  ApiOutputMap,
  DownloadInput,
  DownloadTask,
  FileChooseOptions,
  FileProgress,
  FileToken,
  AvatarUploadInput,
  AvatarUploadResponse,
  CaptchaChallenge,
  DesktopDeviceSession,
  LoginInput,
  LogoutResult,
  RegisterInput,
  RegisterResult,
  PlatformKind,
  SessionId,
  Preferences,
  PreferencesPatch,
  RuntimeInfo,
  SelectedFile,
  SendChatInput,
  SessionSnapshot,
  StagedFileInput,
  TaskId,
  UploadedFile,
  WindowState,
  RtcSignalInput
} from '../../shared/contracts'
import type { RealtimeEvent } from '../../shared/protocol'

export interface PlatformAdapter {
  kind: PlatformKind
  getRuntimeInfo(): Promise<RuntimeInfo>
  window: {
    minimize(): Promise<void>
    toggleMaximize(): Promise<void>
    close(): Promise<void>
    getState(): Promise<WindowState | null>
    onState(listener: (state: WindowState) => void): () => void
  }
  /**
   * Global UI zoom. Only Electron implements it natively; browser preview falls
   * back to CSS zoom in the renderer, so the method stays optional.
   */
  zoom?: {
    get(): Promise<number>
    set(factor: number): Promise<number>
    onChanged(listener: (factor: number) => void): () => void
  }
  session: {
    restore(): Promise<SessionSnapshot>
    login(input: LoginInput): Promise<SessionSnapshot>
    logout(): Promise<LogoutResult>
    captcha?(): Promise<CaptchaChallenge>
    register?(input: RegisterInput): Promise<RegisterResult>
    listDevices?(): Promise<DesktopDeviceSession[]>
    revokeDevice?(sessionId: SessionId): Promise<{ ok: true }>
    uploadAvatar?(input: AvatarUploadInput): Promise<AvatarUploadResponse>
    onChanged(listener: (snapshot: SessionSnapshot) => void): () => void
  }
  api: {
    invoke<K extends ApiOperation>(
      operation: K,
      input: ApiInputMap[K]
    ): Promise<ApiOutputMap[K]>
  }
  realtime?: {
    start(): Promise<void>
    stop(): Promise<void>
    sendChat(input: SendChatInput): Promise<void>
    sendRtc(input: RtcSignalInput): Promise<void>
    onEvent(listener: (event: RealtimeEvent) => void): () => void
  }
  files?: {
    choose(input: FileChooseOptions): Promise<SelectedFile[]>
    stage(input: StagedFileInput): Promise<SelectedFile>
    upload(fileToken: FileToken): Promise<UploadedFile>
    download(input: DownloadInput): Promise<DownloadTask>
    cancel(taskId: TaskId): Promise<void>
    onProgress(listener: (event: FileProgress) => void): () => void
  }
  preferences?: {
    get(): Promise<Preferences>
    update(patch: PreferencesPatch): Promise<Preferences>
  }
}
