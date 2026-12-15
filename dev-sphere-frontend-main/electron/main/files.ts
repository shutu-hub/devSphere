import { promises as fs } from 'node:fs'
import { randomUUID } from 'node:crypto'
import { dialog } from 'electron'
import {
  IPC_CHANNELS,
  createAppError,
  type DownloadInput,
  type DownloadTask,
  type FileChooseOptions,
  type FileProgress,
  type FileToken,
  type SelectedFile,
  type StagedFileInput,
  type TaskId,
  type UploadedFile
} from '../../shared/contracts'
import { getAccessToken } from './session'
import { loadRuntimeConfig } from './storage'
import { getMainWindowSafe } from './window'

type StagedEntry = SelectedFile & { path: string }

const staged = new Map<string, StagedEntry>()
const activeTasks = new Map<string, AbortController>()

export async function chooseFiles(input: FileChooseOptions): Promise<SelectedFile[]> {
  const win = getMainWindowSafe()
  const openOptions = {
    properties: (input.multiple ? ['openFile', 'multiSelections'] : ['openFile']) as Array<
      'openFile' | 'multiSelections'
    >
  }
  const result = win
    ? await dialog.showOpenDialog(win, openOptions)
    : await dialog.showOpenDialog(openOptions)
  if (result.canceled) return []
  const selected: SelectedFile[] = []
  for (const filePath of result.filePaths) {
    const stat = await fs.stat(filePath)
    const token = randomUUID()
    const name = filePath.split(/[/\\]/).pop() || 'file'
    const entry: StagedEntry = {
      token,
      name,
      size: stat.size,
      mime: 'application/octet-stream',
      path: filePath
    }
    staged.set(token, entry)
    selected.push({ token, name, size: entry.size, mime: entry.mime })
  }
  return selected
}

export async function stageFile(_input: StagedFileInput): Promise<SelectedFile> {
  throw createAppError(
    'unsupported',
    'Use files.choose in Electron; blob staging is browser/fixture only',
    { operation: 'files.stage', retryable: false }
  )
}

export async function uploadFile(fileToken: FileToken): Promise<UploadedFile> {
  const entry = staged.get(fileToken)
  if (!entry) {
    throw createAppError('not_found', 'Staged file not found', { operation: 'files.upload' })
  }
  const token = getAccessToken()
  if (!token) {
    throw createAppError('unauthorized', 'Not authenticated', { operation: 'files.upload' })
  }

  const taskId = `up_${fileToken}`
  const controller = new AbortController()
  activeTasks.set(taskId, controller)
  const config = loadRuntimeConfig()

  emitProgress({
    taskId,
    token: fileToken,
    loaded: 0,
    total: entry.size,
    status: 'running'
  })

  try {
    const bytes = await fs.readFile(entry.path)
    const form = new FormData()
    form.append('file', new Blob([bytes]), entry.name)

    const uploadUrl = config.attachmentUploadUrl
    const response = await fetch(uploadUrl, {
      method: 'POST',
      headers: {
        Authorization: `Bearer ${token}`,
        'X-Request-Id': randomUUID()
      },
      body: form,
      signal: controller.signal
    })
    if (!response.ok) {
      throw createAppError('upload_failed', `HTTP ${response.status}`, {
        operation: 'files.upload',
        status: response.status,
        retryable: true
      })
    }
    const json = (await response.json()) as {
      code?: number | string
      msg?: string
      message?: string
      data?: {
        url?: string
        name?: string
        size?: number
        mime?: string
        attachmentId?: string
        mimeType?: string
        sizeBytes?: number | string
        sha256?: string
      } | string
      attachmentId?: string
      name?: string
      mimeType?: string
      sizeBytes?: number | string
      sha256?: string
      status?: string
    }

    // Legacy Result envelope (if gateway wraps)
    if (json.code != null && typeof json.code !== 'string') {
      if (json.code !== 0 && json.code !== 200) {
        throw createAppError('upload_failed', json.msg || 'Upload rejected', {
          operation: 'files.upload'
        })
      }
    }
    if (typeof json.code === 'string' && json.message && !json.attachmentId && !json.data) {
      throw createAppError(json.code, json.message, { operation: 'files.upload' })
    }

    const data = typeof json.data === 'object' && json.data ? json.data : null
    const attachmentId =
      json.attachmentId ??
      (data && typeof data === 'object' ? data.attachmentId : undefined)
    const url = typeof json.data === 'string' ? json.data : data?.url
    if (!attachmentId && !url) {
      throw createAppError('upload_failed', 'Upload response missing attachmentId', {
        operation: 'files.upload'
      })
    }
    emitProgress({
      taskId,
      token: fileToken,
      loaded: entry.size,
      total: entry.size,
      status: 'completed'
    })
    const name =
      json.name ??
      (data && typeof data === 'object' && data.name ? data.name : entry.name)
    const sizeRaw =
      json.sizeBytes ??
      (data && typeof data === 'object' ? data.sizeBytes ?? data.size : undefined)
    const mime =
      json.mimeType ??
      (data && typeof data === 'object' ? data.mimeType ?? data.mime : undefined) ??
      entry.mime
    const sha256 =
      json.sha256 ?? (data && typeof data === 'object' ? data.sha256 : undefined)
    return {
      token: fileToken,
      attachmentId,
      url,
      name,
      size: sizeRaw != null ? Number(sizeRaw) : entry.size,
      mime,
      sha256
    }
  } catch (error) {
    emitProgress({
      taskId,
      token: fileToken,
      loaded: 0,
      total: entry.size,
      status: 'failed',
      error: error instanceof Error ? error.message : String(error)
    })
    throw error
  } finally {
    activeTasks.delete(taskId)
  }
}

export async function downloadFile(input: DownloadInput): Promise<DownloadTask> {
  const win = getMainWindowSafe()
  const saveOptions = { defaultPath: input.suggestedName || 'download' }
  const result = win
    ? await dialog.showSaveDialog(win, saveOptions)
    : await dialog.showSaveDialog(saveOptions)
  if (result.canceled || !result.filePath) {
    return { taskId: randomUUID(), status: 'cancelled' }
  }

  const taskId = randomUUID()
  const controller = new AbortController()
  activeTasks.set(taskId, controller)
  emitProgress({ taskId, loaded: 0, total: 0, status: 'running' })

  try {
    const response = await fetchAttachmentResponse(input, controller.signal)
    if (!response.ok) {
      throw createAppError('download_failed', `HTTP ${response.status}`, {
        operation: 'files.download',
        retryable: true
      })
    }
    const buffer = Buffer.from(await response.arrayBuffer())
    await fs.writeFile(result.filePath, buffer)
    emitProgress({
      taskId,
      loaded: buffer.length,
      total: buffer.length,
      status: 'completed'
    })
    return { taskId, status: 'completed', pathHint: result.filePath }
  } catch (error) {
    emitProgress({
      taskId,
      loaded: 0,
      total: 0,
      status: 'failed',
      error: error instanceof Error ? error.message : String(error)
    })
    throw error
  } finally {
    activeTasks.delete(taskId)
  }
}

async function fetchAttachmentResponse(
  input: DownloadInput,
  signal: AbortSignal
): Promise<Response> {
  if (input.roomId && input.attachmentId) {
    const token = getAccessToken()
    if (!token) {
      throw createAppError('unauthorized', 'Not authenticated', {
        operation: 'files.download'
      })
    }
    const config = loadRuntimeConfig()
    const url =
      `${config.imBaseUrl.replace(/\/$/, '')}/rooms/` +
      `${encodeURIComponent(input.roomId)}/attachments/` +
      `${encodeURIComponent(input.attachmentId)}/content`
    return fetch(url, {
      signal,
      headers: {
        Authorization: `Bearer ${token}`,
        'X-Request-Id': randomUUID()
      }
    })
  }
  if (!input.url) {
    throw createAppError('invalid_input', 'Missing download url or attachmentId', {
      operation: 'files.download'
    })
  }
  return fetch(input.url, { signal })
}

export async function cancelTask(taskId: TaskId): Promise<void> {
  activeTasks.get(taskId)?.abort()
  activeTasks.delete(taskId)
}

function emitProgress(event: FileProgress): void {
  const win = getMainWindowSafe()
  if (!win) return
  win.webContents.send(IPC_CHANNELS.filesProgress, event)
}
