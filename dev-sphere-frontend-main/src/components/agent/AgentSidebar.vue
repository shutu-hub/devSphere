<script setup lang="ts">
import type { ActivityDraft, AgentThread } from '../../features/agent/types'

defineProps<{
  threads: AgentThread[]
  drafts: ActivityDraft[]
  activeThreadId: string | null
  draftCount: number
  pendingCount: number
  label?: string | null
}>()

const emit = defineEmits<{
  create: []
  selectThread: [threadId: string]
  selectDraft: [draftId: string]
  openSettings: []
  openAuth: []
}>()
</script>

<template>
  <div class="sidebar">
    <header>
      <h1>我的 Agent</h1>
      <p>Personal Agent</p>
      <p v-if="label" class="fixture" data-testid="agent-fixture-label">{{ label }}</p>
    </header>
    <button type="button" class="new" data-testid="agent-new-thread" @click="emit('create')">
      + 新对话
    </button>

    <p class="section">最近对话</p>
    <ul class="list">
      <li v-for="thread in threads" :key="thread.id">
        <button
          type="button"
          :class="{ on: thread.id === activeThreadId }"
          :data-testid="`agent-thread-${thread.id}`"
          @click="emit('selectThread', thread.id)"
        >
          <span class="title">{{ thread.title }}</span>
          <span class="preview">{{ thread.preview }}</span>
        </button>
      </li>
    </ul>

    <p class="section">草案与待办</p>
    <button type="button" class="row" data-testid="agent-drafts-entry">
      <span>活动草案</span>
      <span class="badge" aria-label="草案数量">{{ draftCount }}</span>
    </button>
    <ul class="drafts">
      <li v-for="draft in drafts" :key="draft.id">
        <button type="button" @click="emit('selectDraft', draft.id)">
          {{ draft.snapshot.title }}
          <em v-if="draft.dirty">未保存</em>
        </button>
      </li>
    </ul>
    <button type="button" class="row">
      <span>待我确认</span>
      <span class="badge warn" aria-label="待确认数量">{{ pendingCount }}</span>
    </button>

    <div class="footer">
      <button type="button" data-testid="agent-settings" @click="emit('openSettings')">偏好与记忆</button>
      <button type="button" data-testid="agent-auth" @click="emit('openAuth')">授权管理</button>
    </div>
  </div>
</template>

<style scoped>
.sidebar {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  padding: 16px 14px;
}
header h1 {
  margin: 0;
  font-size: 18px;
}
header p {
  margin: 2px 0 0;
  color: var(--ds-color-muted);
  font-size: 12px;
}
.fixture {
  color: #8a5a00 !important;
  margin-top: 6px !important;
}
.new {
  margin-top: 14px;
  border: 0;
  border-radius: 10px;
  background: var(--ds-color-accent);
  color: #fff;
  padding: 10px 12px;
  font-weight: 600;
  cursor: pointer;
}
.section {
  margin: 18px 0 8px;
  font-size: 12px;
  color: var(--ds-color-muted);
  text-transform: none;
}
.list,
.drafts {
  list-style: none;
  margin: 0;
  padding: 0;
  overflow: auto;
}
.list button,
.drafts button,
.row,
.footer button {
  width: 100%;
  text-align: left;
  border: 0;
  background: transparent;
  cursor: pointer;
  border-radius: 10px;
  padding: 8px 10px;
}
.list button {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.list button.on {
  background: #e8f0ff;
}
.title {
  font-size: 14px;
  color: var(--ds-color-ink);
}
.preview {
  font-size: 12px;
  color: var(--ds-color-muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  background: #fff !important;
  border: 1px solid var(--ds-color-border) !important;
  margin-bottom: 6px;
}
.badge {
  min-width: 20px;
  height: 20px;
  border-radius: 999px;
  background: #dce8ff;
  color: #2766c9;
  font-size: 12px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0 6px;
}
.badge.warn {
  background: #ffe8cc;
  color: #9a5b00;
}
.drafts button {
  font-size: 13px;
  color: var(--ds-color-ink);
}
.drafts em {
  font-style: normal;
  color: #9a5b00;
  margin-left: 6px;
  font-size: 11px;
}
.footer {
  margin-top: auto;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding-top: 12px;
}
.footer button {
  color: var(--ds-color-muted);
  font-size: 13px;
}
</style>
