<script setup lang="ts">
import { computed, inject, onMounted, ref } from 'vue'
import { toErrorMessage, type RuntimeInfo } from '../../../shared/contracts'
import { PLATFORM_KEY } from '../../app/providers'
import type { PlatformAdapter } from '../../platform'

const platform = inject<PlatformAdapter>(PLATFORM_KEY)
const runtime = ref<RuntimeInfo | null>(null)
const error = ref<string | null>(null)
const actionMessage = ref('')

const platformLabel = computed(() => runtime.value?.platform ?? platform?.kind ?? 'unknown')
const windowControlsEnabled = computed(() => platformLabel.value === 'electron')

onMounted(async () => {
  if (!platform) {
    error.value = 'Platform adapter is not injected'
    return
  }
  try {
    runtime.value = await platform.getRuntimeInfo()
  } catch (err) {
    error.value = toErrorMessage(err)
  }
})

async function runWindowAction(action: 'minimize' | 'maximize' | 'close'): Promise<void> {
  if (!platform) return
  if (!windowControlsEnabled.value) {
    actionMessage.value = '浏览器预览中窗口控制已禁用'
    return
  }
  try {
    if (action === 'minimize') await platform.window.minimize()
    if (action === 'maximize') await platform.window.toggleMaximize()
    if (action === 'close') await platform.window.close()
    actionMessage.value = `已调用 ${action}`
  } catch (err) {
    actionMessage.value = toErrorMessage(err)
  }
}
</script>

<template>
  <section class="ready-panel">
    <p class="eyebrow">DevSphere Desktop</p>
    <h1>开发环境已就绪</h1>
    <p class="lead">
      最小桌面骨架可独立运行，不依赖后端服务。当前路由：
      <code>/chat</code>
    </p>

    <dl class="meta">
      <div>
        <dt>运行平台</dt>
        <dd>{{ platformLabel }}</dd>
      </div>
      <div>
        <dt>应用名</dt>
        <dd>{{ runtime?.appName ?? 'DevSphere' }}</dd>
      </div>
      <div v-if="runtime?.versions.electron">
        <dt>Electron</dt>
        <dd>{{ runtime.versions.electron }}</dd>
      </div>
      <div v-if="runtime?.versions.chrome">
        <dt>Chromium</dt>
        <dd>{{ runtime.versions.chrome }}</dd>
      </div>
      <div v-if="runtime?.versions.node">
        <dt>Node</dt>
        <dd>{{ runtime.versions.node }}</dd>
      </div>
    </dl>

    <p v-if="error" class="error">{{ error }}</p>

    <div class="actions">
      <button type="button" :disabled="!windowControlsEnabled" @click="runWindowAction('minimize')">
        最小化
      </button>
      <button type="button" :disabled="!windowControlsEnabled" @click="runWindowAction('maximize')">
        最大化/还原
      </button>
      <button type="button" :disabled="!windowControlsEnabled" @click="runWindowAction('close')">
        关闭
      </button>
    </div>
    <p class="hint">
      {{
        windowControlsEnabled
          ? '窗口控制通过 preload 暴露的类型化接口调用。'
          : '浏览器预览使用 Web 适配器，窗口控制按钮保持禁用。'
      }}
    </p>
    <p v-if="actionMessage" class="action-msg">{{ actionMessage }}</p>
  </section>
</template>
