<script setup lang="ts">
import { ref } from 'vue'
import type { AgentMessage, AgentReplyStatus } from '../../features/agent/types'
import AppButton from '../ui/AppButton.vue'
import AppState from '../ui/AppState.vue'

defineProps<{
  threadTitle: string
  messages: AgentMessage[]
  status: AgentReplyStatus
  error?: string | null
  label?: string | null
  contextChip?: string
}>()

const emit = defineEmits<{
  ask: [text: string]
  stop: []
  retry: [text: string]
  copySuggestion: [messageId: string]
}>()

const draft = ref('')
const lastPrompt = ref('')

function send(text?: string): void {
  const value = (text ?? draft.value).trim()
  if (!value) return
  lastPrompt.value = value
  emit('ask', value)
  draft.value = ''
}
</script>

<template>
  <section class="conversation" aria-label="私人 Agent 对话区">
    <header>
      <div>
        <h1>私人 Agent</h1>
        <p>本次对话 · {{ threadTitle }}</p>
        <p v-if="label" class="fixture">{{ label }} · 私人上下文 · 非公开 AI 接待</p>
      </div>
      <button type="button" class="history" disabled title="历史记录服务未接入">历史</button>
    </header>

    <div class="thread" data-testid="agent-thread">
      <article
        v-for="message in messages"
        :key="message.id"
        :class="['bubble', message.role]"
        :data-testid="`agent-msg-${message.role}`"
      >
        <p>{{ message.pending ? '正在根据私人上下文组织回答…' : message.text }}</p>
        <div v-if="message.suggestion" class="suggestion">
          <p class="sug-title">{{ message.suggestion.title }}</p>
          <p class="sug-source">{{ message.suggestion.sourceLabel }}</p>
          <ul>
            <li v-for="field in message.suggestion.fields" :key="field.key">
              <strong>{{ field.label }}</strong> {{ field.value }}
            </li>
          </ul>
          <AppButton
            size="sm"
            variant="secondary"
            data-testid="copy-suggestion"
            @click="emit('copySuggestion', message.id)"
          >
            复制到草案
          </AppButton>
        </div>
      </article>
      <AppState
        v-if="status === 'error'"
        status="error"
        title="私人 Agent 回复失败"
        :description="error ?? ''"
        @retry="emit('retry', lastPrompt)"
      />
    </div>

    <form class="composer" @submit.prevent="send()">
      <span v-if="contextChip" class="chip">{{ contextChip }}</span>
      <input
        v-model="draft"
        data-testid="agent-input"
        :disabled="status === 'loading' || status === 'streaming'"
        placeholder="描述你想组织的活动或协调偏好…"
        aria-label="私人 Agent 输入"
      />
      <AppButton
        v-if="status === 'loading' || status === 'streaming'"
        type="button"
        variant="secondary"
        data-testid="agent-stop"
        @click="emit('stop')"
      >
        停止
      </AppButton>
      <AppButton v-else type="submit" data-testid="agent-send">发送</AppButton>
    </form>
  </section>
</template>

<style scoped>
.conversation {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  padding: 16px 18px;
}
header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 12px;
}
header h1 {
  margin: 0;
  font-size: 18px;
}
header p {
  margin: 4px 0 0;
  color: var(--ds-color-muted);
  font-size: 13px;
}
.fixture {
  color: #8a5a00 !important;
}
.history {
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 8px;
  padding: 6px 10px;
  color: var(--ds-color-muted);
}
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
.bubble.user {
  align-self: flex-end;
  background: #e8f6ee;
}
.bubble.agent {
  align-self: flex-start;
}
.bubble p {
  margin: 0;
  line-height: 1.6;
}
.suggestion {
  margin-top: 10px;
  padding: 10px;
  border-radius: 10px;
  background: #f5f8fd;
}
.sug-title {
  font-weight: 600;
}
.sug-source {
  font-size: 12px;
  color: #8a5a00;
  margin-top: 4px !important;
}
.suggestion ul {
  margin: 8px 0;
  padding-left: 18px;
  font-size: 13px;
}
.composer {
  display: flex;
  gap: 8px;
  align-items: center;
  border-top: 1px solid var(--ds-color-border);
  padding-top: 12px;
}
.chip {
  flex-shrink: 0;
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 999px;
  padding: 6px 10px;
  font-size: 12px;
  color: var(--ds-color-muted);
}
.composer input {
  flex: 1;
  min-width: 0;
  border: 1px solid var(--ds-color-border);
  border-radius: 12px;
  padding: 12px 14px;
  font: inherit;
}
</style>
