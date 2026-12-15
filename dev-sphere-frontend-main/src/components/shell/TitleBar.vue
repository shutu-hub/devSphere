<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { getPlatform } from '../../platform'
import AppIcon from '../ui/AppIcon.vue'

withDefaults(
  defineProps<{
    title: string
    brand?: string
    variant?: 'default' | 'auth'
    /** Compact fixture demo chip in the title bar (not a full-height banner). */
    fixtureHint?: boolean
  }>(),
  {
    brand: 'DevSphere',
    variant: 'default',
    fixtureHint: false
  }
)

const platform = getPlatform()
const controlsEnabled = computed(() => platform.kind === 'electron')
const maximized = ref(false)
let stopState: (() => void) | null = null

onMounted(async () => {
  if (!controlsEnabled.value) return
  try {
    const state = await platform.window.getState()
    maximized.value = Boolean(state?.isMaximized)
  } catch {
    maximized.value = false
  }
  stopState = platform.window.onState((state) => {
    maximized.value = state.isMaximized
  })
})

onUnmounted(() => {
  stopState?.()
})

async function onMinimize(): Promise<void> {
  if (!controlsEnabled.value) return
  await platform.window.minimize()
}

async function onToggleMaximize(): Promise<void> {
  if (!controlsEnabled.value) return
  await platform.window.toggleMaximize()
}

async function onClose(): Promise<void> {
  if (!controlsEnabled.value) return
  await platform.window.close()
}

function onDblClick(): void {
  void onToggleMaximize()
}
</script>

<template>
  <header
    class="title-bar"
    :class="{ 'title-bar--auth': variant === 'auth' }"
    @dblclick="onDblClick"
  >
    <div class="brand-block">
      <span class="brand-logo" aria-hidden="true">D</span>
      <span class="brand">{{ brand }}</span>
    </div>

    <div v-if="variant !== 'auth' && title" class="title-center" aria-hidden="true">
      <span class="page-title">{{ title }}</span>
    </div>

    <div class="title-right">
      <button
        v-if="fixtureHint"
        type="button"
        class="fixture-chip"
        title="Fixture 演示数据：固定外壳样例，非真实后端"
      >
        演示数据
      </button>
      <div class="window-controls" :class="{ disabled: !controlsEnabled }">
        <button type="button" aria-label="最小化" :disabled="!controlsEnabled" @click="onMinimize">
          <AppIcon name="minimize" :size="14" />
        </button>
        <button
          type="button"
          :aria-label="maximized ? '还原' : '最大化'"
          :disabled="!controlsEnabled"
          @click="onToggleMaximize"
        >
          <AppIcon :name="maximized ? 'restore' : 'maximize'" :size="13" />
        </button>
        <button type="button" class="close" aria-label="关闭" :disabled="!controlsEnabled" @click="onClose">
          <AppIcon name="close" :size="14" />
        </button>
      </div>
    </div>
  </header>
</template>

<style scoped>
.title-bar {
  position: relative;
  display: grid;
  grid-template-columns: 1fr auto 1fr;
  align-items: center;
  height: var(--ds-titlebar-height);
  padding: 0 6px 0 14px;
  border-bottom: 1px solid var(--ds-shell-border);
  background: var(--ds-titlebar-bg);
  -webkit-app-region: drag;
  user-select: none;
  flex-shrink: 0;
}

.title-bar--auth {
  grid-template-columns: 1fr auto;
  background: #fff;
}

.brand-block {
  grid-column: 1;
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  justify-self: start;
}

.brand-logo {
  width: 18px;
  height: 18px;
  border-radius: 4px;
  display: inline-grid;
  place-items: center;
  background: linear-gradient(145deg, #3ecf8e 0%, #2bb673 100%);
  color: #fff;
  font-size: 11px;
  font-weight: 800;
  line-height: 1;
}

.brand {
  font-size: 12px;
  font-weight: 600;
  color: #3c434c;
}

.title-center {
  grid-column: 2;
  justify-self: center;
  max-width: 48vw;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  pointer-events: none;
}

.page-title {
  color: #8d939c;
  font-size: 12px;
  font-weight: 500;
}

.title-right {
  /* Pin to the last column even when the center title is hidden, so the
   * window controls never fall into the centered auto column (e.g. chat). */
  grid-column: 3;
  justify-self: end;
  display: flex;
  align-items: center;
  gap: 8px;
  -webkit-app-region: no-drag;
}

/* Auth title bars only have brand + controls (two columns). */
.title-bar--auth .title-right {
  grid-column: 2;
}

.fixture-chip {
  border: 1px solid #f0d9a8;
  background: #fff8eb;
  color: #8a5a00;
  font-size: 11px;
  line-height: 1;
  padding: 4px 8px;
  border-radius: 999px;
  cursor: help;
}

.window-controls {
  display: flex;
  gap: 2px;
}

.window-controls button {
  width: 36px;
  height: 26px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: #4b515a;
  cursor: pointer;
  display: grid;
  place-items: center;
  -webkit-app-region: no-drag;
}

.window-controls button:hover:not(:disabled) {
  background: #e1e4e8;
}

.window-controls button:disabled {
  opacity: 0.65;
  cursor: default;
}

.window-controls button.close:hover:not(:disabled) {
  background: #f8d7d4;
  color: var(--ds-color-danger);
}

/* The centered page title competes with the controls on phone-sized viewports. */
@media (max-width: 560px) {
  .title-center {
    display: none;
  }
}
</style>
