import { nextTick, ref, type Ref } from 'vue'

export interface UseMessageScrollOptions {
  container: Ref<HTMLElement | null>
  onReachTop?: () => void
  bottomThresholdPx?: number
}

export function useMessageScroll(options: UseMessageScrollOptions) {
  const stickToBottom = ref(true)
  const anchorLocalKey = ref<string | null>(null)
  const anchorOffset = ref(0)

  function isNearBottom(): boolean {
    const el = options.container.value
    if (!el) return true
    const threshold = options.bottomThresholdPx ?? 80
    return el.scrollHeight - el.scrollTop - el.clientHeight <= threshold
  }

  function onScroll(): void {
    stickToBottom.value = isNearBottom()
    const el = options.container.value
    if (!el) return
    if (el.scrollTop <= 24) options.onReachTop?.()
  }

  function captureAnchor(): void {
    const el = options.container.value
    if (!el) return
    const children = el.querySelectorAll<HTMLElement>('[data-local-key]')
    for (const child of children) {
      const rect = child.getBoundingClientRect()
      const parentRect = el.getBoundingClientRect()
      if (rect.bottom >= parentRect.top) {
        anchorLocalKey.value = child.dataset.localKey ?? null
        anchorOffset.value = rect.top - parentRect.top
        return
      }
    }
  }

  async function restoreAnchor(): Promise<void> {
    await nextTick()
    const el = options.container.value
    const key = anchorLocalKey.value
    if (!el || !key) return
    const child = el.querySelector<HTMLElement>(`[data-local-key="${CSS.escape(key)}"]`)
    if (!child) return
    const parentRect = el.getBoundingClientRect()
    const rect = child.getBoundingClientRect()
    const delta = rect.top - parentRect.top - anchorOffset.value
    el.scrollTop += delta
  }

  async function scrollToBottom(force = false): Promise<void> {
    if (!force && !stickToBottom.value) return
    await nextTick()
    const el = options.container.value
    if (!el) return
    el.scrollTop = el.scrollHeight
    stickToBottom.value = true
  }

  async function remeasureAfterExpand(): Promise<void> {
    if (stickToBottom.value) {
      await scrollToBottom(true)
      return
    }
    await restoreAnchor()
  }

  return {
    stickToBottom,
    onScroll,
    captureAnchor,
    restoreAnchor,
    scrollToBottom,
    remeasureAfterExpand,
    isNearBottom
  }
}
