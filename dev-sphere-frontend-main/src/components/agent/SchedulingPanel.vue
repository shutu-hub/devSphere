<script setup lang="ts">
import type { SharedActivity } from '../../features/activity/types'
import {
  availabilityLabel,
  participationLabel,
  selectedAvailabilitySummary
} from '../../features/activity/mappers'
import AppButton from '../ui/AppButton.vue'
import AppState from '../ui/AppState.vue'

defineProps<{
  activity: SharedActivity | null
  status: 'idle' | 'loading' | 'ready' | 'error' | 'unsupported'
  error?: string | null
  label?: string | null
  selectedSummary?: string | null
}>()

const emit = defineEmits<{
  select: [candidateId: string]
  preview: []
  retry: []
}>()

function onKeySelect(event: KeyboardEvent, candidateId: string): void {
  if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    emit('select', candidateId)
  }
}

function sourceLabel(source: string): string {
  switch (source) {
    case 'self':
      return '本人'
    case 'authorized-agent':
      return '已授权 Agent'
    case 'manual':
      return '人工录入'
    default:
      return '未知'
  }
}
</script>

<template>
  <section class="scheduling" aria-label="时间协调">
    <AppState v-if="status === 'loading'" status="loading" title="正在加载协调信息" />
    <AppState
      v-else-if="status === 'error' || status === 'unsupported'"
      status="error"
      :title="error ?? '协调服务不可用'"
      @retry="emit('retry')"
    />
    <template v-else-if="activity">
      <header>
        <div>
          <h2>时间协调</h2>
          <p>
            <span class="pill">待你确认</span>
            <span v-if="label" class="fixture">{{ label }}</span>
          </p>
        </div>
      </header>

      <div class="scroll">
        <h3>{{ activity.title }}</h3>
        <dl class="props">
          <div>
            <dt>形式</dt>
            <dd>{{ activity.format }}</dd>
          </div>
          <div>
            <dt>时长</dt>
            <dd>{{ activity.durationLabel }}</dd>
          </div>
          <div>
            <dt>时区</dt>
            <dd>{{ activity.timezone }}</dd>
          </div>
          <div>
            <dt>状态</dt>
            <dd>{{ activity.status }}</dd>
          </div>
        </dl>

        <p class="section">参与者</p>
        <ul class="people">
          <li v-for="p in activity.participants" :key="p.id">
            <img :src="p.avatarUrl || undefined" :alt="p.name" width="28" height="28" />
            <div>
              <strong>{{ p.name }}</strong>
              <span>{{ p.role }}</span>
            </div>
            <div class="badges">
              <span class="part">{{ participationLabel(p.participation) }}</span>
              <span class="avail">{{ availabilityLabel(p.availability) }}</span>
              <span class="src">来源：{{ sourceLabel(p.availabilitySource) }}</span>
              <span v-if="p.checkedAt" class="time">检查于 {{ p.checkedAt }}</span>
            </div>
          </li>
        </ul>

        <p class="section">候选时间</p>
        <AppState
          v-if="!activity.candidates.length"
          status="empty"
          title="暂无候选时间"
          description="服务未返回可协调时段，或忙闲查询未授权。"
        />
        <ul v-else class="candidates" role="listbox" aria-label="候选时间列表">
          <li
            v-for="c in activity.candidates"
            :key="c.id"
            role="option"
            tabindex="0"
            :aria-selected="c.id === activity.selectedCandidateId"
            :class="{ on: c.id === activity.selectedCandidateId }"
            :data-testid="`candidate-${c.id}`"
            @click="emit('select', c.id)"
            @keydown="onKeySelect($event, c.id)"
          >
            <div>
              <strong>{{ c.label }}</strong>
              <p>
                {{ c.availableCount }}/{{ c.participantTotal }} 可用
                <span class="hint">（忙闲，不等于已确认参加）</span>
              </p>
              <p class="meta">更新于 {{ c.updatedAt }} · {{ c.timezone }}</p>
            </div>
            <span v-if="c.id === activity.selectedCandidateId" class="chosen">已选</span>
          </li>
        </ul>

        <p class="summary" data-testid="availability-summary">
          {{ selectedSummary ?? selectedAvailabilitySummary(activity) }}
        </p>
        <p v-if="error" class="err">{{ error }}</p>
      </div>

      <footer>
        <AppButton
          data-testid="open-invite-preview"
          :disabled="!activity.selectedCandidateId"
          @click="emit('preview')"
        >
          预览邀请
        </AppButton>
      </footer>
    </template>
  </section>
</template>

<style scoped>
.scheduling {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}
header {
  padding: 14px 16px 8px;
  border-bottom: 1px solid var(--ds-color-border);
}
header h2 {
  margin: 0;
  font-size: 16px;
}
header p {
  margin: 6px 0 0;
  display: flex;
  gap: 8px;
  font-size: 12px;
}
.pill {
  background: #ffe8cc;
  color: #9a5b00;
  border-radius: 999px;
  padding: 2px 8px;
}
.fixture {
  color: #8a5a00;
}
.scroll {
  flex: 1;
  overflow: auto;
  padding: 12px 16px;
}
h3 {
  margin: 0 0 10px;
  font-size: 18px;
}
.props {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
  margin: 0 0 12px;
}
.props div {
  background: #f8fafc;
  border-radius: 10px;
  padding: 8px 10px;
}
dt {
  font-size: 11px;
  color: var(--ds-color-muted);
}
dd {
  margin: 2px 0 0;
  font-size: 13px;
}
.section {
  margin: 12px 0 8px;
  font-size: 12px;
  color: var(--ds-color-muted);
}
.people,
.candidates {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.people li {
  display: grid;
  grid-template-columns: 28px 72px 1fr;
  gap: 8px;
  align-items: start;
  padding: 8px;
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
}
.people img {
  border-radius: 50%;
  background: #dfe8f8;
}
.people strong {
  display: block;
  font-size: 13px;
}
.people span {
  font-size: 11px;
  color: var(--ds-color-muted);
}
.badges {
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-size: 11px;
}
.part {
  color: #2766c9;
}
.avail {
  color: #1f7a5c;
}
.candidates li {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  border: 1px solid var(--ds-color-border);
  border-radius: 12px;
  padding: 10px 12px;
  cursor: pointer;
  background: #fff;
}
.candidates li.on {
  border-color: var(--ds-color-accent);
  background: #edf4ff;
  box-shadow: inset 3px 0 0 var(--ds-color-accent);
}
.candidates strong {
  font-size: 14px;
}
.candidates p {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--ds-color-muted);
}
.hint {
  color: #9a5b00;
}
.chosen {
  align-self: center;
  color: var(--ds-color-accent);
  font-size: 12px;
  font-weight: 600;
}
.summary {
  margin-top: 12px;
  font-size: 13px;
  color: var(--ds-color-ink);
}
.err {
  color: var(--ds-color-danger);
  font-size: 13px;
}
footer {
  padding: 12px 16px;
  border-top: 1px solid var(--ds-color-border);
  display: flex;
  justify-content: flex-end;
}
</style>
