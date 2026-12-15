<script setup lang="ts">
import { computed, ref } from 'vue'
import { getPlatform } from '../../platform'
import { highlightCode } from '../../utils/highlight'
import AppIcon from '../ui/AppIcon.vue'

const props = defineProps<{
  code: string
  language?: string
}>()

const copied = ref(false)
const isFixture = computed(() => getPlatform().kind === 'fixture')
const highlighted = computed(() => highlightCode(props.code, props.language))
const languageLabel = computed(() => props.language?.trim() || 'code')

async function copy(): Promise<void> {
  try {
    await navigator.clipboard.writeText(props.code)
    copied.value = true
    setTimeout(() => {
      copied.value = false
    }, 1200)
  } catch {
    copied.value = false
  }
}
</script>

<template>
  <div class="code-message">
    <div class="code-message__bar">
      <span class="lang">{{ languageLabel }}</span>
      <div class="actions">
        <button v-if="isFixture" type="button" disabled title="AI 分析暂未接入">AI 分析</button>
        <button type="button" :aria-label="copied ? '已复制' : '复制代码'" @click="copy">
          <AppIcon name="copy" :size="14" />
          <span>{{ copied ? '已复制' : '复制' }}</span>
        </button>
      </div>
    </div>
    <div class="code-message__body">
      <pre><code class="hljs" v-html="highlighted"></code></pre>
    </div>
    <p v-if="isFixture" class="code-message__hint">1 条优化建议（仅你可见 · 演示样例）</p>
  </div>
</template>

<style scoped>
.code-message {
  box-sizing: border-box;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  overflow: hidden;
  background: #f7f9fc;
  color: var(--ds-color-ink);
  /* Fixed 420px. `contain: inline-size` stops the <pre> scrollWidth from
     leaking out as this card's max-content contribution — without it the
     parent bubble stretches to the longest code line and leaves a large empty
     band to the right of the 420px card. */
  width: min(420px, 100%);
  max-width: 100%;
}

.code-message__bar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 8px 10px;
  background: #eef2f8;
  font-size: 12px;
  border-bottom: 1px solid var(--ds-color-border);
}

.lang {
  font-weight: 600;
  color: #4a5568;
}

.actions {
  display: flex;
  gap: 8px;
}

.actions button {
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
  padding: 0;
}

.actions button:disabled {
  color: #9aa5b5;
  cursor: not-allowed;
}

/* Only the <pre> scrolls: a second horizontal scroller here produced a stray
   scrollbar plus dead space under the code. */
.code-message__body {
  max-width: 100%;
  overflow: hidden;
}

pre {
  margin: 0;
  padding: 12px;
  overflow-x: auto;
  overflow-y: auto;
  max-height: 280px;
  max-width: 100%;
  background: #fbfcfe;
  scrollbar-width: thin;
  scrollbar-color: var(--ds-chat-track, #d3d7dd) transparent;
}

pre::-webkit-scrollbar {
  height: 8px;
  width: 8px;
}

pre::-webkit-scrollbar-thumb {
  background: var(--ds-chat-track, #d3d7dd);
  border-radius: 4px;
}

pre::-webkit-scrollbar-track {
  background: transparent;
}

code {
  font-family: Consolas, "Cascadia Mono", "Courier New", monospace;
  font-size: 12px;
  white-space: pre;
  color: #243447;
}

.code-message__hint {
  margin: 0;
  padding: 8px 10px;
  background: #f0f4fa;
  color: var(--ds-color-muted);
  font-size: 11px;
  border-top: 1px solid var(--ds-color-border);
}

.code-message__body :deep(.hljs-keyword),
.code-message__body :deep(.hljs-selector-tag),
.code-message__body :deep(.hljs-built_in) {
  color: #7c3aed;
}

.code-message__body :deep(.hljs-string),
.code-message__body :deep(.hljs-regexp),
.code-message__body :deep(.hljs-attribute) {
  color: #0e7490;
}

.code-message__body :deep(.hljs-comment),
.code-message__body :deep(.hljs-quote) {
  color: #94a3b8;
  font-style: italic;
}

.code-message__body :deep(.hljs-number),
.code-message__body :deep(.hljs-literal) {
  color: #c2410c;
}

.code-message__body :deep(.hljs-title),
.code-message__body :deep(.hljs-function),
.code-message__body :deep(.hljs-section) {
  color: #1d4ed8;
}

.code-message__body :deep(.hljs-variable),
.code-message__body :deep(.hljs-params) {
  color: #334155;
}
</style>
