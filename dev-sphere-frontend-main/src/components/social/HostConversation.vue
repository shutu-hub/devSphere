<script setup lang="ts">
import { ref } from 'vue'
import type { HostMessage } from '../../features/social/types'
import AppButton from '../ui/AppButton.vue'
import AppState from '../ui/AppState.vue'

defineProps<{
  hostName: string
  messages: HostMessage[]
  followUps: string[]
  status: 'idle' | 'streaming' | 'error' | 'ready'
  error?: string | null
  label?: string | null
}>()

const emit = defineEmits<{
  ask: [text: string]
  stop: []
  retry: []
}>()

const draft = ref('')

function send(text?: string): void {
  const value = (text ?? draft.value).trim()
  if (!value) return
  emit('ask', value)
  draft.value = ''
}
</script>

<template>
  <section class="host" aria-label="公开 AI 接待对话">
    <header>
      <h1>{{ hostName }}的 AI 分身</h1>
      <p>基于她授权公开的故事回答 · 不是本人实时回复</p>
      <p v-if="label" class="fixture">{{ label }} · 未调用真实 AI 或 IM</p>
    </header>
    <div class="thread" data-testid="host-thread">
      <article v-for="message in messages" :key="message.id" :class="['bubble', message.role]">
        <p>{{ message.pending ? '正在根据公开资料组织回答…' : message.text }}</p>
        <p v-for="cite in message.citations" :key="cite.label" class="cite">{{ cite.label }}</p>
      </article>
      <AppState
        v-if="status === 'error'"
        status="error"
        title="接待失败"
        :description="error ?? ''"
        @retry="emit('retry')"
      />
    </div>
    <div class="follow">
      <button v-for="item in followUps" :key="item" type="button" @click="send(item)">{{ item }}</button>
    </div>
    <form class="composer" @submit.prevent="send()">
      <input v-model="draft" :disabled="status === 'streaming'" placeholder="问问她公开分享的故事…" />
      <AppButton v-if="status === 'streaming'" type="button" variant="secondary" @click="emit('stop')">停止</AppButton>
      <AppButton v-else type="submit">发送</AppButton>
    </form>
    <p class="disclaimer">AI 回答仅供参考，具体想法请向本人确认。离开页面会取消未完成的演示回复。</p>
  </section>
</template>

<style scoped>
.host { display: flex; flex-direction: column; min-height: 0; flex: 1; }
header h1 { margin: 0; font-size: 20px; }
header p { margin: 4px 0 0; color: var(--ds-color-muted); font-size: 13px; }
.fixture { color: #8a5a00 !important; }
.thread {
  flex: 1;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px 0;
}
.bubble {
  max-width: 78%;
  padding: 12px 14px;
  border-radius: 14px;
  background: #fff;
  border: 1px solid var(--ds-color-border);
}
.bubble.user { align-self: flex-end; background: #e8f6ee; }
.bubble p { margin: 0; line-height: 1.6; }
.cite {
  margin: 8px 0 0 !important;
  padding: 6px 8px;
  background: #f5f8fd;
  border-radius: 8px;
  font-size: 12px;
  color: #2766c9;
}
.follow { display: flex; flex-wrap: wrap; gap: 8px; }
.follow button {
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 999px;
  padding: 6px 12px;
  cursor: pointer;
}
.composer { display: flex; gap: 8px; margin-top: 12px; }
.composer input {
  flex: 1;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  padding: 10px 12px;
}
.disclaimer { margin: 8px 0 0; font-size: 12px; color: var(--ds-color-muted); }
</style>
