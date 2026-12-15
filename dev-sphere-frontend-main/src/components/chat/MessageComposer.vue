<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { toErrorMessage } from '../../../shared/contracts'
import { CODE_LANGUAGES } from '../../features/im/codeLanguages'
import type { StickerItem } from '../../features/im/stickerData'
import { useComposer } from '../../features/im/useComposer'
import type { MessageContent } from '../../features/im/types'
import { getPlatform } from '../../platform'
import { useSettingsStore } from '../../stores/settingsStore'
import { useUiStore } from '../../stores/uiStore'
import { inferMime, isImageName } from '../../utils/fileMime'
import AppIcon from '../ui/AppIcon.vue'
import AttachmentQueue from './AttachmentQueue.vue'
import EmojiStickerPanel from './EmojiStickerPanel.vue'

const props = defineProps<{
  roomId: string | null
  draft?: string
  suggestion?: string | null
}>()

const emit = defineEmits<{
  send: [content: MessageContent]
  draft: [text: string]
}>()

const settings = useSettingsStore()
const ui = useUiStore()
const suggestionDismissed = ref(false)
const emojiOpen = ref(false)
const emojiButton = ref<HTMLElement | null>(null)
const attachOpen = ref(false)
const attachRoot = ref<HTMLElement | null>(null)
const savedSelection = ref({ start: 0, end: 0 })
let stopProgress: (() => void) | null = null
const sendKeyRef = computed<'enter' | 'ctrlEnter'>(() =>
  settings.sendKey === 'ctrl-enter' ? 'ctrlEnter' : 'enter'
)

const showSuggestion = computed(
  () => Boolean(props.suggestion) && !suggestionDismissed.value && Boolean(props.roomId)
)

const {
  text,
  attachments,
  codeMode,
  codeLanguage,
  canSend,
  setComposing,
  handleKeydown,
  addAttachment,
  updateAttachment,
  removeAttachment,
  submit,
  sendSticker
} = useComposer({
  sendKey: sendKeyRef,
  onSend: async ({ content }) => {
    emit('send', content)
    return true
  }
})

/** Per-room composer isolation: text + attachments must not leak across rooms. */
const draftsByRoom = new Map<
  string,
  { text: string; attachments: typeof attachments.value; codeMode: boolean }
>()

watch(
  () => props.draft,
  (value) => {
    if (value != null && value !== text.value) text.value = value
  },
  { immediate: true }
)

watch(
  () => props.roomId,
  (nextId, prevId) => {
    suggestionDismissed.value = false
    emojiOpen.value = false
    attachOpen.value = false
    if (prevId) {
      draftsByRoom.set(prevId, {
        text: text.value,
        attachments: [...attachments.value],
        codeMode: codeMode.value
      })
    }
    const saved = nextId ? draftsByRoom.get(nextId) : undefined
    text.value = saved?.text ?? ''
    attachments.value = saved ? [...saved.attachments] : []
    codeMode.value = saved?.codeMode ?? false
  }
)

watch(text, (value) => emit('draft', value))

/* ---------------------------------------------------------------------------
 * Auto-grow textarea: the editor keeps a comfortable empty height (min), grows
 * with multi-line input and stops at max (its own scrollbar takes over).
 * Both bounds come from the scoped CSS custom properties below so sizes stay in
 * one place.
 * ------------------------------------------------------------------------- */
const inputRef = ref<HTMLTextAreaElement | null>(null)

const TEXT_MIN_FALLBACK = 76
const TEXT_MAX_FALLBACK = 220

function resizeInput(): void {
  const el = inputRef.value
  if (!el) return
  const styles = getComputedStyle(el)
  const min = parseFloat(styles.getPropertyValue('--composer-text-min')) || TEXT_MIN_FALLBACK
  const max = parseFloat(styles.getPropertyValue('--composer-text-max')) || TEXT_MAX_FALLBACK
  el.style.height = 'auto'
  const content = el.scrollHeight
  el.style.height = `${Math.min(Math.max(content, min), max)}px`
  el.style.overflowY = content > max ? 'auto' : 'hidden'
}

watch([text, () => props.roomId], resizeInput, { flush: 'post' })

function onDocumentPointerDown(event: MouseEvent): void {
  if (!attachOpen.value) return
  if (attachRoot.value?.contains(event.target as Node)) return
  attachOpen.value = false
}

function onDocumentKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || !attachOpen.value) return
  attachOpen.value = false
}

onMounted(() => {
  resizeInput()
  window.addEventListener('resize', resizeInput)
  document.addEventListener('mousedown', onDocumentPointerDown)
  window.addEventListener('keydown', onDocumentKeydown)
  subscribeUploadProgress()
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', resizeInput)
  document.removeEventListener('mousedown', onDocumentPointerDown)
  window.removeEventListener('keydown', onDocumentKeydown)
  stopProgress?.()
  stopProgress = null
})

function showToast(message: string, tone: 'info' | 'success' | 'error' = 'info'): void {
  ui.pushToast(message, tone)
}

async function chooseAttachments(options?: {
  accept?: string[]
  imageOnly?: boolean
}): Promise<void> {
  const platform = getPlatform()
  const fileApi = platform.files
  if (!fileApi) {
    showToast('当前环境不支持文件上传', 'info')
    return
  }
  if (!props.roomId) return
  if (codeMode.value) {
    showToast('请先退出代码块模式再添加附件', 'info')
    return
  }
  emojiOpen.value = false

  let files
  try {
    files = await fileApi.choose({ multiple: true, accept: options?.accept })
  } catch (error) {
    showToast(toErrorMessage(error), 'error')
    return
  }

  if (options?.imageOnly) {
    files = files.filter((file) => isImageName(file.name, file.mime))
    if (!files.length) {
      showToast('请选择图片文件', 'info')
      return
    }
  }

  for (const file of files) {
    const mime = inferMime(file.name, file.mime)
    addAttachment({
      token: file.token,
      name: file.name,
      size: file.size,
      mime,
      status: 'staged',
      progress: 0
    })
    updateAttachment(file.token, { status: 'uploading', progress: 5 })
    try {
      const uploaded = await fileApi.upload(file.token)
      updateAttachment(file.token, {
        status: 'uploaded',
        progress: 100,
        url: uploaded.url,
        attachmentId: uploaded.attachmentId,
        sha256: uploaded.sha256
      })
    } catch (error) {
      updateAttachment(file.token, {
        status: 'failed',
        progress: 0,
        error: toErrorMessage(error)
      })
    }
  }
}

function toggleAttach(): void {
  if (!attachOpen.value) emojiOpen.value = false
  attachOpen.value = !attachOpen.value
}

function pickFiles(): void {
  attachOpen.value = false
  void chooseAttachments()
}

function pickImages(): void {
  attachOpen.value = false
  void chooseAttachments({ accept: ['image/*'], imageOnly: true })
}

async function retryUpload(token: string): Promise<void> {
  const platform = getPlatform()
  if (!platform.files) {
    showToast('当前环境不支持文件上传', 'info')
    return
  }
  updateAttachment(token, { status: 'uploading', progress: 5, error: undefined })
  try {
    const uploaded = await platform.files.upload(token)
    updateAttachment(token, {
      status: 'uploaded',
      progress: 100,
      url: uploaded.url,
      attachmentId: uploaded.attachmentId,
      sha256: uploaded.sha256
    })
  } catch (error) {
    updateAttachment(token, {
      status: 'failed',
      error: toErrorMessage(error)
    })
  }
}

async function cancelUpload(token: string): Promise<void> {
  const item = attachments.value.find((entry) => entry.token === token)
  const platform = getPlatform()
  if (item?.taskId && platform.files?.cancel) {
    try {
      await platform.files.cancel(item.taskId)
    } catch {
      // Cancelling is best-effort; removing the card is the visible result.
    }
  }
  removeAttachment(token)
}

function subscribeUploadProgress(): void {
  const fileApi = getPlatform().files
  if (!fileApi?.onProgress) return
  stopProgress = fileApi.onProgress((event) => {
    if (!event.token) return
    const current = attachments.value.find((item) => item.token === event.token)
    if (!current) return
    if (event.status === 'running') {
      const percent =
        event.total > 0 ? (event.loaded / event.total) * 100 : Math.max(current.progress, 5)
      if (current.status === 'uploading') {
        updateAttachment(event.token, {
          progress: Math.min(99, Math.max(current.progress, percent)),
          taskId: event.taskId
        })
      }
      return
    }
    if (event.status === 'completed') {
      updateAttachment(event.token, {
        taskId: event.taskId,
        progress: current.status === 'failed' ? current.progress : 100,
        status: current.status === 'failed' ? 'failed' : current.status
      })
      return
    }
    if (event.status === 'failed' && current.status !== 'uploaded') {
      updateAttachment(event.token, {
        status: 'failed',
        error: event.error ?? '上传失败',
        taskId: event.taskId
      })
    }
  })
}

function toggleCodeMode(): void {
  if (!codeMode.value && attachments.value.length > 0) {
    showToast('代码块不能与附件同时发送，请先移除附件', 'info')
    return
  }
  codeMode.value = !codeMode.value
  if (codeMode.value) {
    emojiOpen.value = false
    void nextTick(() => inputRef.value?.focus())
  }
}

function saveSelection(): void {
  const el = inputRef.value
  savedSelection.value = {
    start: el?.selectionStart ?? text.value.length,
    end: el?.selectionEnd ?? text.value.length
  }
}

function toggleEmoji(): void {
  if (!emojiOpen.value) {
    saveSelection()
    attachOpen.value = false
  }
  emojiOpen.value = !emojiOpen.value
}

function closeEmoji(): void {
  emojiOpen.value = false
  void nextTick(() => inputRef.value?.focus())
}

function insertAtSelection(snippet: string, selectStart?: number, selectEnd?: number): void {
  const start = Math.min(savedSelection.value.start, text.value.length)
  const end = Math.min(savedSelection.value.end, text.value.length)
  text.value = text.value.slice(0, start) + snippet + text.value.slice(end)
  const caretStart = start + (selectStart ?? snippet.length)
  const caretEnd = start + (selectEnd ?? selectStart ?? snippet.length)
  savedSelection.value = { start: caretStart, end: caretEnd }
  void nextTick(() => {
    const el = inputRef.value
    if (!el) return
    el.focus()
    el.setSelectionRange(caretStart, caretEnd)
    resizeInput()
  })
}

function insertEmoji(emoji: string): void {
  insertAtSelection(emoji)
}

function wrapInlineCode(): void {
  const el = inputRef.value
  if (!el) return
  const start = el.selectionStart ?? text.value.length
  const end = el.selectionEnd ?? start
  savedSelection.value = { start, end }
  const selected = text.value.slice(start, end)
  if (selected) {
    insertAtSelection('`' + selected + '`', 1, selected.length + 1)
  } else {
    insertAtSelection('``', 1, 1)
  }
}

function onEditorKeydown(event: KeyboardEvent): void {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'e' && !codeMode.value) {
    event.preventDefault()
    wrapInlineCode()
    return
  }
  const isSendEnter =
    event.key === 'Enter' &&
    !event.isComposing &&
    (sendKeyRef.value === 'enter'
      ? !event.shiftKey
      : event.ctrlKey || event.metaKey)
  if (isSendEnter) emojiOpen.value = false
  handleKeydown(event)
}

function submitFromButton(): void {
  emojiOpen.value = false
  void submit()
}

async function onSelectSticker(sticker: StickerItem): Promise<void> {
  emojiOpen.value = false
  const ok = await sendSticker({ url: sticker.url, name: `贴纸 · ${sticker.label}` })
  if (!ok) showToast('贴纸发送失败，请稍后重试', 'error')
}

function onPaste(event: ClipboardEvent): void {
  const plain = event.clipboardData?.getData('text/plain')
  if (plain == null) return
  event.preventDefault()
  const target = event.target as HTMLTextAreaElement
  const start = target.selectionStart ?? text.value.length
  const end = target.selectionEnd ?? start
  text.value = text.value.slice(0, start) + plain + text.value.slice(end)
  void nextTick(resizeInput)
}

const hint = computed(() =>
  sendKeyRef.value === 'enter' ? 'Enter 发送 · Shift + Enter 换行' : 'Ctrl + Enter 发送'
)
</script>

<template>
  <footer class="composer" data-testid="message-composer">
    <div v-if="showSuggestion" class="composer__suggestion">
      <span>{{ suggestion }}</span>
      <button type="button" aria-label="关闭建议" @click="suggestionDismissed = true">
        <AppIcon name="close" :size="14" />
      </button>
    </div>

    <div class="composer__surface">
      <div v-if="$slots.quote" class="composer__quote">
        <slot name="quote" />
      </div>
      <textarea
        ref="inputRef"
        v-model="text"
        class="composer__input"
        rows="1"
        :disabled="!roomId"
        :placeholder="roomId ? '输入消息…' : '选择会话后输入'"
        @keydown="onEditorKeydown"
        @compositionstart="setComposing(true)"
        @compositionend="setComposing(false)"
        @paste="onPaste"
        @blur="saveSelection"
      />

      <div v-if="attachments.length" class="composer__attachments">
        <AttachmentQueue
          :items="attachments"
          @remove="removeAttachment"
          @retry="retryUpload"
          @cancel="cancelUpload"
        />
      </div>

      <div class="composer__toolbar">
        <div class="composer__tools">
          <button
            ref="emojiButton"
            type="button"
            class="composer__tool"
            :disabled="!roomId"
            :aria-expanded="emojiOpen"
            aria-haspopup="dialog"
            data-tip="表情与贴纸"
            aria-label="表情与贴纸"
            @click.stop="toggleEmoji"
          >
            <AppIcon name="emoji" :size="20" />
          </button>
          <div ref="attachRoot" class="composer__attach">
            <button
              type="button"
              class="composer__tool"
              :class="{ 'is-active': attachOpen }"
              :disabled="!roomId || codeMode"
              :data-tip="codeMode ? '代码块模式下不可添加附件' : '添加附件'"
              :aria-label="codeMode ? '代码块模式下不可添加附件' : '添加附件'"
              :aria-expanded="attachOpen"
              aria-haspopup="menu"
              @click.stop="toggleAttach"
            >
              <AppIcon name="paperclip" :size="20" />
            </button>
            <div v-if="attachOpen" class="composer__attach-menu" role="menu" @click.stop>
              <button
                type="button"
                class="composer__attach-item"
                role="menuitem"
                @click="pickImages"
              >
                <AppIcon name="image" :size="18" />
                <span>发送图片</span>
              </button>
              <button
                type="button"
                class="composer__attach-item"
                role="menuitem"
                @click="pickFiles"
              >
                <AppIcon name="folder" :size="18" />
                <span>发送文件</span>
              </button>
            </div>
          </div>
          <button
            type="button"
            class="composer__tool"
            :class="{ 'is-active': codeMode }"
            :disabled="!roomId"
            :data-tip="codeMode ? '切换为文本' : '代码块 · Ctrl/⌘+E 行内代码'"
            :aria-label="codeMode ? '切换为文本' : '代码块，Ctrl 或 Command 加 E 插入行内代码'"
            :aria-pressed="codeMode"
            @click="toggleCodeMode"
          >
            <AppIcon name="code" :size="20" />
          </button>
        </div>

        <label v-if="codeMode" class="composer__lang-wrap">
          <span class="sr-only">代码语言</span>
          <select v-model="codeLanguage" class="composer__lang" aria-label="代码语言">
            <option v-for="lang in CODE_LANGUAGES" :key="lang.id" :value="lang.id">
              {{ lang.label }}
            </option>
          </select>
        </label>

        <div class="composer__actions">
          <button
            type="button"
            class="composer__send"
            :disabled="!canSend || !roomId"
            :data-tip="hint"
            :aria-label="`发送（${hint}）`"
            @click="submitFromButton"
          >
            发送
          </button>
        </div>
      </div>
    </div>

    <EmojiStickerPanel
      :open="emojiOpen"
      :anchor-el="emojiButton"
      @close="closeEmoji"
      @select-emoji="insertEmoji"
      @select-sticker="onSelectSticker"
    />
  </footer>
</template>

<style scoped>
/* ---------------------------------------------------------------------------
 * Composer visual tokens (scoped to the chat input only).
 * ------------------------------------------------------------------------- */
.composer {
  --composer-surface-bg: var(--ds-composer-bg, #fbfbfb);
  --composer-surface-border: var(--ds-composer-border, #e3e5e8);
  --composer-surface-border-focus: #c2d9ce;
  --composer-radius: 12px;
  --composer-pad-x: 14px;
  --composer-pad-top: 12px;
  --composer-pad-bottom: 10px;
  --composer-gap: 8px;

  --composer-text-size: 15px;
  --composer-text-line: 1.55;
  --composer-text-min: 58px;
  --composer-text-max: 220px;
  --composer-text-color: var(--ds-chat-text, #1f2329);
  --composer-placeholder: #a2a8b1;

  --composer-toolbar-min: 34px;
  --composer-tool-size: 34px;
  --composer-tool-gap: 6px;
  --composer-tool-radius: 6px;
  --composer-tool-color: #565d67;
  --composer-tool-hover: var(--ds-chat-divider, #eef0f2);
  --composer-tool-active: #e4e7ea;

  --composer-send-width: 72px;
  --composer-send-height: 38px;
  --composer-send-radius: 8px;
  --composer-send-font: 14px;
  --composer-send-disabled-bg: #eceff1;
  --composer-send-disabled-fg: #a3a9b1;

  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: var(--composer-gap);
  padding: 12px 16px 14px;
  background: var(--ds-chat-panel-bg, #fafafa);
}

.composer__suggestion {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--ds-chat-accent-soft, #e4f7ee);
  color: #4d6a5d;
  font-size: 12px;
}

.composer__suggestion button {
  border: 0;
  background: transparent;
  color: var(--ds-color-muted);
  cursor: pointer;
  display: grid;
  place-items: center;
}

.composer__quote {
  margin-bottom: 2px;
}

/* Single rounded surface shared by the editor, attachments and the toolbars. */
.composer__surface {
  box-sizing: border-box;
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: var(--composer-gap);
  padding: var(--composer-pad-top) var(--composer-pad-x) var(--composer-pad-bottom);
  border: 1px solid var(--composer-surface-border);
  border-radius: var(--composer-radius);
  background: var(--composer-surface-bg);
  transition: border-color 0.15s ease, box-shadow 0.15s ease;
}

.composer__surface:focus-within {
  border-color: var(--composer-surface-border-focus);
  box-shadow: 0 0 0 3px rgba(16, 173, 118, 0.07);
}

.composer__input {
  display: block;
  width: 100%;
  min-width: 0;
  min-height: var(--composer-text-min);
  max-height: var(--composer-text-max);
  margin: 0;
  padding: 0;
  border: 0;
  outline: none;
  resize: none;
  background: transparent;
  color: var(--composer-text-color);
  font-family: inherit;
  font-size: var(--composer-text-size);
  line-height: var(--composer-text-line);
  overflow-y: hidden;
}

.composer__input::placeholder {
  color: var(--composer-placeholder);
}

.composer__input:disabled {
  cursor: not-allowed;
}

.composer__attachments {
  min-width: 0;
  /* ~2 attachment cards stay fully visible, more scrolls inside. */
  max-height: 124px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.composer__toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--composer-gap);
  min-height: var(--composer-toolbar-min);
}

.composer__tools {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--composer-tool-gap);
  row-gap: 4px;
  min-width: 0;
}

/* Merged attachment entry: one paperclip button that opens a small menu
 * (image / file) instead of two separate toolbar icons. */
.composer__attach {
  position: relative;
  display: flex;
  flex-shrink: 0;
}

.composer__attach-menu {
  position: absolute;
  bottom: calc(100% + 8px);
  left: 0;
  z-index: 30;
  display: grid;
  min-width: 148px;
  padding: 6px;
  gap: 2px;
  background: #fff;
  border: 1px solid #e3e5e8;
  border-radius: 10px;
  box-shadow: 0 8px 24px rgba(15, 23, 32, 0.12);
}

.composer__attach-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--composer-text-color);
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  white-space: nowrap;
}

.composer__attach-item:hover {
  background: var(--composer-tool-hover);
}

.composer__attach-item:focus-visible {
  outline: 2px solid var(--ds-chat-accent, #10ad76);
  outline-offset: -2px;
}

/* Global `.app-icon` (nav chips) paints icons accent-on-muted; inside the
 * composer icons must inherit the button colour and stay background-free. */
.composer :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

.composer__tool {
  position: relative;
  display: grid;
  place-items: center;
  width: var(--composer-tool-size);
  height: var(--composer-tool-size);
  padding: 0;
  border: 0;
  border-radius: var(--composer-tool-radius);
  background: transparent;
  color: var(--composer-tool-color);
  cursor: pointer;
  flex-shrink: 0;
  transition: background-color 0.12s ease, color 0.12s ease;
}

.composer__tool:hover:not(:disabled) {
  background: var(--composer-tool-hover);
  color: #333;
}

.composer__tool:active:not(:disabled) {
  background: var(--composer-tool-active);
}

.composer__tool.is-active,
.composer__tool.is-active:hover {
  background: var(--ds-chat-accent-soft, #e4f7ee);
  color: var(--ds-chat-accent-strong, #0c9665);
}

.composer__tool:disabled {
  opacity: 1;
  color: #b9bec7;
  cursor: not-allowed;
}

.composer__tool:focus-visible,
.composer__send:focus-visible {
  outline: 2px solid var(--ds-chat-accent, #10ad76);
  outline-offset: 2px;
}

.composer__lang-wrap {
  flex-shrink: 0;
}

.composer__lang {
  height: 28px;
  padding: 0 8px;
  border: 1px solid var(--composer-surface-border);
  border-radius: 6px;
  background: #fff;
  color: #4d545d;
  font-family: inherit;
  font-size: 12px;
  outline: none;
  cursor: pointer;
}

.composer__lang:focus-visible {
  border-color: var(--composer-surface-border-focus);
  box-shadow: 0 0 0 2px rgb(16 173 118 / 10%);
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border: 0;
}

.composer__actions {
  display: flex;
  align-items: center;
  gap: var(--composer-gap);
  margin-left: auto;
  flex-shrink: 0;
}

.composer__send {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--composer-send-width);
  height: var(--composer-send-height);
  padding: 0;
  border: 0;
  border-radius: var(--composer-send-radius);
  background: var(--ds-chat-accent, #10ad76);
  color: #fff;
  font-family: inherit;
  font-size: var(--composer-send-font);
  font-weight: 500;
  line-height: 1;
  cursor: pointer;
  flex-shrink: 0;
  transition: background-color 0.12s ease;
}

.composer__send:hover:not(:disabled) {
  background: var(--ds-chat-accent-strong, #0c9665);
}

.composer__send:active:not(:disabled) {
  background: #0a8156;
}

.composer__send:disabled {
  opacity: 1;
  background: var(--composer-send-disabled-bg);
  color: var(--composer-send-disabled-fg);
  cursor: not-allowed;
}

/* Lightweight in-component tooltip (no clipping: the surface has no overflow). */
.composer__tool[data-tip]::after,
.composer__send[data-tip]::after {
  content: attr(data-tip);
  position: absolute;
  bottom: calc(100% + 8px);
  left: 50%;
  transform: translateX(-50%);
  z-index: 20;
  padding: 4px 8px;
  border-radius: 6px;
  background: rgba(32, 42, 56, 0.92);
  color: #fff;
  font-size: 12px;
  font-weight: 400;
  line-height: 1.5;
  white-space: nowrap;
  opacity: 0;
  visibility: hidden;
  pointer-events: none;
  transition: opacity 0.12s ease;
}

.composer__send[data-tip]::after {
  left: auto;
  right: 0;
  transform: none;
}

.composer__tool[data-tip]:hover::after,
.composer__tool[data-tip]:focus-visible::after,
.composer__send[data-tip]:hover::after,
.composer__send[data-tip]:focus-visible::after {
  opacity: 1;
  visibility: visible;
}

/* Narrower panels: tighter gutters, slightly lower growth cap. */
@media (max-width: 900px) {
  .composer {
    --composer-pad-x: 13px;
    --composer-pad-top: 13px;
    --composer-pad-bottom: 9px;
    --composer-text-max: 172px;
    padding: 8px 12px 10px;
  }
}

/* Very narrow: drop unavailable placeholder tools so the enabled tools and
 * the send button stay on one line. */
@media (max-width: 480px) {
  .composer__tool:disabled {
    display: none;
  }

  .composer__attach:has(> .composer__tool:disabled) {
    display: none;
  }
}

@media (max-width: 420px) {
  .composer {
    --composer-tool-size: 38px;
    --composer-tool-gap: 2px;
  }
}

/* Touch devices: larger hit areas. */
@media (pointer: coarse) {
  .composer {
    --composer-tool-size: 44px;
    --composer-tool-gap: 4px;
    --composer-send-width: 80px;
    --composer-send-height: 44px;
  }
}
</style>
