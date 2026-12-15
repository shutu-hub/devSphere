<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { getPlatform } from '../../platform'
import { FIXTURE_TOPIC } from '../../platform/imFixtureData'
import { useConversationStore } from '../../stores/conversationStore'
import { useGroupStore } from '../../stores/groupStore'
import { useMessageStore } from '../../stores/messageStore'
import AppAvatar from '../ui/AppAvatar.vue'
import AppIcon from '../ui/AppIcon.vue'
import AppState from '../ui/AppState.vue'

const props = defineProps<{
  roomId: string | null
}>()

const emit = defineEmits<{
  close: []
}>()

const tab = ref<'overview' | 'members' | 'files'>('overview')
const conversations = useConversationStore()
const groups = useGroupStore()
const messages = useMessageStore()
const platform = getPlatform()
const isFixture = computed(() => platform.kind === 'fixture')

const conversation = computed(() =>
  props.roomId ? conversations.items.find((c) => c.id === props.roomId) ?? null : null
)

const isGroup = computed(() => conversation.value?.type === 1)
const panelTitle = computed(() => (isGroup.value ? '群聊信息' : '会话信息'))

const sharedFiles = computed(() => {
  if (!props.roomId) return []
  const out: Array<{ key: string; name: string; size?: number; mime?: string }> = []
  for (const message of messages.roomMessages(props.roomId)) {
    if (message.content.kind === 'file') {
      out.push({
        key: message.localKey,
        name: message.content.name,
        size: message.content.size,
        mime: message.content.mime
      })
    } else if (message.content.kind === 'rich') {
      for (const item of message.content.attachments) {
        if (item.kind !== 'file') continue
        out.push({
          key: `${message.localKey}_${item.key}`,
          name: item.name,
          size: item.size,
          mime: item.mime
        })
      }
    }
  }
  return out
})

function fileType(name: string): string {
  const ext = name.split('.').pop()?.toUpperCase() ?? ''
  return ext && ext !== name.toUpperCase() ? ext.slice(0, 4) : 'FILE'
}

const fixtureTasks = [
  { id: 't1', label: '分页逻辑', done: true },
  { id: 't2', label: '交互说明文档', done: true },
  { id: 't3', label: '边界情况验证', done: false }
]

const fixtureQuestion = { text: '文件大小限制是多少？', when: '3 小时前' }

const fixtureRoles: Record<string, string> = {
  林予: '消息模块',
  陈默: '文件与存储',
  周然: '后端 API'
}

watch(
  () => [props.roomId, conversation.value?.type] as const,
  async ([roomId, type]) => {
    tab.value = 'overview'
    if (roomId && type === 1) {
      await groups.loadGroup(roomId)
    }
  },
  { immediate: true }
)
</script>

<template>
  <aside class="info-panel" data-testid="chat-info-panel">
    <header class="info-panel__header">
      <div>
        <h3>{{ panelTitle }}</h3>
        <p v-if="conversation">{{ conversation.name }}</p>
      </div>
      <button type="button" class="close-btn" aria-label="关闭信息面板" @click="emit('close')">
        <AppIcon name="close" :size="16" />
      </button>
    </header>

    <AppState
      v-if="!roomId"
      status="empty"
      title="会话信息"
      description="选择会话后显示概览"
    />
    <template v-else>
      <div class="info-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'overview'"
          :class="{ active: tab === 'overview' }"
          @click="tab = 'overview'"
        >
          概览
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'members'"
          :class="{ active: tab === 'members' }"
          :disabled="!isGroup"
          @click="tab = 'members'"
        >
          成员
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'files'"
          :class="{ active: tab === 'files' }"
          @click="tab = 'files'"
        >
          文件
        </button>
      </div>

      <div class="info-panel__body">
        <div v-if="tab === 'overview'" class="section">
          <template v-if="isFixture">
            <h4>会话主题</h4>
            <div class="topic-card">
              <strong>{{ FIXTURE_TOPIC.title }}</strong>
              <p>{{ FIXTURE_TOPIC.summary }}</p>
            </div>
          </template>

          <h4>本周摘要</h4>
          <template v-if="isFixture">
            <ul class="task-list">
              <li v-for="task in fixtureTasks" :key="task.id">
                <label>
                  <input type="checkbox" class="switch-like" :checked="task.done" disabled />
                  <span :class="{ done: task.done }">{{ task.label }}</span>
                </label>
              </li>
            </ul>
            <div class="pending-q">
              <strong>待回应问题</strong>
              <p>{{ fixtureQuestion.text }}</p>
              <span>{{ fixtureQuestion.when }}</span>
            </div>
          </template>
          <p v-else class="muted">AI 周报能力未接入</p>
          <button type="button" class="linkish" disabled title="周报生成暂未接入">生成周报</button>

          <template v-if="isGroup">
            <h4>成员预览</h4>
            <ul v-if="groups.members.length" class="member-preview">
              <li v-for="member in groups.members.slice(0, 5)" :key="member.uid">
                <AppAvatar :name="member.username" :src="member.avatar" :size="32" />
                <span class="member-text">
                  <strong>{{ member.username }}</strong>
                  <small>
                    {{
                      isFixture
                        ? fixtureRoles[member.username] || (member.isOwner ? '群主' : '成员')
                        : member.isOwner
                          ? '群主'
                          : '成员'
                    }}
                  </small>
                </span>
              </li>
            </ul>
            <p v-else class="muted">暂无成员信息</p>
          </template>

          <h4>共享文件</h4>
          <ul v-if="sharedFiles.length" class="file-preview">
            <li v-for="file in sharedFiles.slice(0, 4)" :key="file.key">
              <span class="file-type">{{ fileType(file.name) }}</span>
              <span class="file-name">{{ file.name }}</span>
            </li>
          </ul>
          <p v-else class="muted">暂无共享文件</p>

          <div class="switches">
            <label class="switch-row">
              <span>AI 主持</span>
              <input type="checkbox" disabled title="AI 主持暂未接入" />
            </label>
            <label class="switch-row">
              <span>消息免打扰</span>
              <input
                type="checkbox"
                :checked="Boolean(conversation?.muted)"
                :title="conversation?.muted ? '已开启本机免打扰' : '仅本机生效'"
                @change="roomId && conversations.toggleMuted(roomId)"
              />
            </label>
          </div>
          <button type="button" class="more-settings" disabled title="更多群设置暂未开放">
            更多群设置
          </button>
        </div>

        <div v-else-if="tab === 'members'" class="section">
          <AppState v-if="groups.loading" status="loading" title="加载成员" />
          <AppState
            v-else-if="groups.error"
            status="error"
            title="成员加载失败"
            :description="groups.error"
            @retry="roomId && groups.loadGroup(roomId)"
          />
          <ul v-else class="member-preview">
            <li v-for="member in groups.members" :key="member.uid">
              <AppAvatar :name="member.username" :src="member.avatar" :size="32" />
              <span class="member-text">
                <strong>{{ member.username }}</strong>
                <small>{{ member.isOwner ? '群主' : '成员' }}</small>
              </span>
            </li>
          </ul>
        </div>

        <div v-else class="section">
          <ul v-if="sharedFiles.length" class="file-preview">
            <li v-for="file in sharedFiles" :key="file.key">
              <span class="file-type">{{ fileType(file.name) }}</span>
              <span class="file-name">{{ file.name }}</span>
            </li>
          </ul>
          <p v-else class="muted">暂无文件消息</p>
        </div>
      </div>
    </template>
  </aside>
</template>

<style scoped>
.info-panel {
  display: flex;
  flex-direction: column;
  border-left: 1px solid var(--ds-chat-border);
  background: #fff;
  min-height: 0;
  min-width: 0;
  height: 100%;
}

.info-panel__header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  padding: 16px 16px 8px;
  flex-shrink: 0;
}

.info-panel__header h3 {
  margin: 0;
  font-size: 16px;
  color: var(--ds-chat-text);
}

.info-panel__header p,
.muted {
  margin: 4px 0 0;
  color: var(--ds-color-muted);
  font-size: 12px;
}

.info-panel :deep(.app-icon) {
  background: transparent;
  color: inherit;
}

.close-btn {
  border: 0;
  background: transparent;
  color: #6f7681;
  width: 32px;
  height: 32px;
  border-radius: 8px;
  cursor: pointer;
  display: grid;
  place-items: center;
}

.close-btn:hover {
  background: #f3f6fb;
}

.info-tabs {
  display: flex;
  gap: 16px;
  padding: 0 16px;
  border-bottom: 1px solid var(--ds-chat-border);
  flex-shrink: 0;
}

.info-tabs button {
  position: relative;
  border: 0;
  background: transparent;
  color: var(--ds-color-muted);
  padding: 8px 2px 10px;
  cursor: pointer;
  font-size: 13px;
}

.info-tabs button.active {
  color: var(--ds-chat-accent);
  font-weight: 600;
}

.info-tabs button.active::after {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  bottom: -1px;
  height: 2px;
  background: var(--ds-chat-accent);
  border-radius: 2px;
}

.info-panel__body {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 14px 16px 20px;
}

.section {
  display: grid;
  gap: 10px;
}

.section h4 {
  margin: 8px 0 0;
  font-size: 13px;
  color: #3d444d;
}

.topic-card {
  display: grid;
  gap: 4px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--ds-chat-accent-soft, #e4f7ee);
}

.topic-card strong {
  font-size: 13px;
  color: var(--ds-chat-accent-strong, #0c9665);
}

.topic-card p {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: #4d6a5d;
}

.task-list,
.member-preview,
.file-preview {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 8px;
}

.task-list label {
  display: flex;
  gap: 8px;
  align-items: center;
  font-size: 13px;
}

.task-list .done {
  color: var(--ds-color-muted);
  text-decoration: line-through;
}

.pending-q {
  padding: 10px;
  border-radius: 8px;
  background: #f7f9fc;
  display: grid;
  gap: 4px;
}

.pending-q p {
  margin: 0;
  font-size: 13px;
}

.pending-q span {
  color: var(--ds-color-muted);
  font-size: 11px;
}

.member-preview li,
.file-preview li {
  display: flex;
  align-items: center;
  gap: 10px;
}

.member-text {
  display: grid;
  gap: 2px;
  min-width: 0;
}

.member-text strong,
.file-name {
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.member-text small {
  color: var(--ds-color-muted);
  font-size: 12px;
}

.file-type {
  width: 32px;
  height: 32px;
  border-radius: 8px;
  background: #eef1f4;
  color: #5f6670;
  display: grid;
  place-items: center;
  font-size: 10px;
  font-weight: 700;
  flex-shrink: 0;
}

.switches {
  display: grid;
  gap: 8px;
  margin-top: 8px;
}

.switch-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  font-size: 13px;
}

.switch-row input[type='checkbox'] {
  width: 36px;
  height: 20px;
  accent-color: var(--ds-chat-accent);
}

.linkish,
.more-settings {
  border: 0;
  background: transparent;
  color: var(--ds-chat-accent-strong);
  text-align: left;
  padding: 0;
  font-size: 13px;
  cursor: pointer;
}

.linkish:disabled,
.more-settings:disabled {
  color: #9aa5b5;
  cursor: not-allowed;
}
</style>
