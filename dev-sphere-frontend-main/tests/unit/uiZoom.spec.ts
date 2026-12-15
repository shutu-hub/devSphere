import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import {
  clampUiZoom,
  UI_ZOOM_DEFAULT,
  UI_ZOOM_MAX,
  UI_ZOOM_MIN,
  UI_ZOOM_STEP
} from '../../shared/zoom'
import { resetPlatformForTests, setPlatformForTests, type PlatformAdapter } from '../../src/platform'
import { createWebAdapter } from '../../src/platform/web'
import { matchZoomShortcut, useUiZoomStore } from '../../src/stores/uiZoomStore'

function pressKey(init: KeyboardEventInit): void {
  window.dispatchEvent(new KeyboardEvent('keydown', init))
}

describe('ui zoom', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    resetPlatformForTests()
    window.localStorage.clear()
    document.documentElement.style.zoom = ''
  })

  afterEach(() => {
    resetPlatformForTests()
  })

  it('clamps and rounds the factor', () => {
    expect(clampUiZoom(0.1)).toBe(UI_ZOOM_MIN)
    expect(clampUiZoom(9)).toBe(UI_ZOOM_MAX)
    expect(clampUiZoom(0.8734)).toBe(0.87)
    expect(clampUiZoom(Number.NaN)).toBe(UI_ZOOM_DEFAULT)
  })

  it('matches the zoom shortcuts only with ctrl/cmd', () => {
    expect(matchZoomShortcut(new KeyboardEvent('keydown', { code: 'Minus', ctrlKey: true }))).toBe(
      'out'
    )
    expect(matchZoomShortcut(new KeyboardEvent('keydown', { code: 'Equal', ctrlKey: true }))).toBe(
      'in'
    )
    expect(matchZoomShortcut(new KeyboardEvent('keydown', { code: 'Digit0', ctrlKey: true }))).toBe(
      'reset'
    )
    expect(matchZoomShortcut(new KeyboardEvent('keydown', { code: 'Minus' }))).toBeNull()
    expect(
      matchZoomShortcut(new KeyboardEvent('keydown', { code: 'Minus', ctrlKey: true, altKey: true }))
    ).toBeNull()
  })

  it('falls back to css zoom when the platform has no native zoom', async () => {
    setPlatformForTests(createWebAdapter())
    const store = useUiZoomStore()
    await store.init()

    expect(store.factor).toBe(UI_ZOOM_DEFAULT)
    expect(store.label).toBe(`${Math.round(UI_ZOOM_DEFAULT * 100)}%`)
    // 100% leaves no inline zoom at all.
    expect(document.documentElement.style.zoom).toBe('')

    await store.zoomOut()
    expect(store.factor).toBe(UI_ZOOM_DEFAULT - UI_ZOOM_STEP)
    expect(document.documentElement.style.zoom).toBe(String(UI_ZOOM_DEFAULT - UI_ZOOM_STEP))

    await store.set(0.1)
    expect(store.factor).toBe(UI_ZOOM_MIN)

    await store.reset()
    expect(store.factor).toBe(UI_ZOOM_DEFAULT)

    store.dispose()
  })

  it('applies keyboard shortcuts', async () => {
    setPlatformForTests(createWebAdapter())
    const store = useUiZoomStore()
    await store.init()

    pressKey({ code: 'Minus', key: '-', ctrlKey: true })
    expect(store.factor).toBe(UI_ZOOM_DEFAULT - UI_ZOOM_STEP)

    pressKey({ code: 'Equal', key: '=', ctrlKey: true })
    expect(store.factor).toBe(UI_ZOOM_DEFAULT)

    store.dispose()
    pressKey({ code: 'Minus', key: '-', ctrlKey: true })
    expect(store.factor).toBe(UI_ZOOM_DEFAULT)
  })

  it('delegates to the native zoom bridge and follows its broadcasts', async () => {
    let applied = 0.8
    let listener: ((factor: number) => void) | null = null
    const adapter: PlatformAdapter = {
      ...createWebAdapter(),
      zoom: {
        async get() {
          return applied
        },
        async set(factor: number) {
          applied = factor
          return factor
        },
        onChanged(next) {
          listener = next
          return () => {
            listener = null
          }
        }
      }
    }
    setPlatformForTests(adapter)

    const store = useUiZoomStore()
    await store.init()
    expect(store.factor).toBe(0.8)

    await store.zoomIn()
    expect(applied).toBe(0.85)
    expect(store.factor).toBe(0.85)

    listener?.(0.95)
    expect(store.factor).toBe(0.95)
    // Native zoom owns the page; no CSS fallback is layered on top of it.
    expect(document.documentElement.style.zoom).toBe('')

    store.dispose()
  })
})
