import { computed, ref, unref, type MaybeRef } from 'vue'
import type { RichMessageAttachment } from '../../../shared/codec'
import type { MessageContent } from './types'

export interface ComposerAttachment {
  token: string
  taskId?: string
  name: string
  size: number
  mime: string
  status: 'staged' | 'uploading' | 'uploaded' | 'failed'
  progress: number
  url?: string
  attachmentId?: string
  sha256?: string
  error?: string
}

export interface UseComposerOptions {
  sendKey?: MaybeRef<'enter' | 'ctrlEnter'>
  onSend: (payload: {
    content: MessageContent
    attachments: ComposerAttachment[]
  }) => Promise<boolean> | boolean
}

export function useComposer(options: UseComposerOptions) {
  const text = ref('')
  const isComposing = ref(false)
  const attachments = ref<ComposerAttachment[]>([])
  const codeMode = ref(false)
  const codeLanguage = ref('typescript')
  const busy = ref(false)

  const canSend = computed(() => {
    if (busy.value) return false
    if (attachments.value.some((a) => a.status === 'uploading')) return false
    if (attachments.value.some((a) => a.status === 'failed')) return false
    if (attachments.value.some((a) => a.status === 'staged')) return false
    if (codeMode.value && attachments.value.length > 0) return false
    return text.value.trim().length > 0 || attachments.value.some((a) => a.status === 'uploaded')
  })

  function setComposing(value: boolean): void {
    isComposing.value = value
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (isComposing.value || event.isComposing) return
    const sendKey = unref(options.sendKey) ?? 'enter'
    const wantSend =
      sendKey === 'enter'
        ? event.key === 'Enter' && !event.shiftKey
        : event.key === 'Enter' && (event.ctrlKey || event.metaKey)

    if (wantSend) {
      event.preventDefault()
      void submit()
    }
  }

  function addAttachment(file: ComposerAttachment): void {
    attachments.value = [...attachments.value, file]
  }

  function updateAttachment(token: string, patch: Partial<ComposerAttachment>): void {
    attachments.value = attachments.value.map((item) =>
      item.token === token ? { ...item, ...patch } : item
    )
  }

  function removeAttachment(token: string): void {
    attachments.value = attachments.value.filter((item) => item.token !== token)
  }

  function toRichAttachment(item: ComposerAttachment): RichMessageAttachment {
    return {
      key: item.token,
      kind: item.mime.startsWith('image/') ? 'image' : 'file',
      url: item.url ?? '',
      name: item.name,
      size: item.size,
      mime: item.mime,
      attachmentId: item.attachmentId,
      sha256: item.sha256
    }
  }

  async function submit(): Promise<boolean> {
    if (!canSend.value) return false
    busy.value = true
    try {
      const uploaded = attachments.value.filter(
        (a) => a.status === 'uploaded' && (a.attachmentId || a.url)
      )
      const trimmed = text.value.trim()
      let content: MessageContent

      if (codeMode.value && trimmed) {
        content = {
          kind: 'code',
          code: text.value,
          language: codeLanguage.value
        }
      } else if (uploaded.length === 1 && !trimmed) {
        const file = uploaded[0]!
        if (file.mime.startsWith('image/')) {
          content = {
            kind: 'image',
            url: file.url ?? '',
            attachmentId: file.attachmentId,
            name: file.name,
            mime: file.mime
          }
        } else {
          content = {
            kind: 'file',
            url: file.url ?? '',
            name: file.name,
            size: file.size,
            mime: file.mime,
            attachmentId: file.attachmentId,
            sha256: file.sha256
          }
        }
      } else if (uploaded.length > 0) {
        content = {
          kind: 'rich',
          text: trimmed,
          attachments: uploaded.map(toRichAttachment)
        }
      } else if (trimmed) {
        content = { kind: 'text', text: trimmed }
      } else {
        return false
      }

      const ok = await options.onSend({
        content,
        attachments: [...attachments.value]
      })
      if (ok) {
        text.value = ''
        attachments.value = []
        codeMode.value = false
      }
      return ok
    } finally {
      busy.value = false
    }
  }

  /** Stickers are standalone image messages; they do not consume the draft. */
  async function sendSticker(input: { url: string; name: string }): Promise<boolean> {
    if (busy.value || !input.url) return false
    busy.value = true
    try {
      return await options.onSend({
        content: {
          kind: 'image',
          url: input.url,
          name: input.name,
          mime: 'image/svg+xml'
        },
        attachments: []
      })
    } finally {
      busy.value = false
    }
  }

  return {
    text,
    isComposing,
    attachments,
    codeMode,
    codeLanguage,
    busy,
    canSend,
    setComposing,
    handleKeydown,
    addAttachment,
    updateAttachment,
    removeAttachment,
    submit,
    sendSticker
  }
}
