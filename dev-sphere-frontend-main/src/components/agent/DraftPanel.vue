<script setup lang="ts">
import { computed, ref } from 'vue'
import type { ActivityDraft } from '../../features/agent/types'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'

const props = defineProps<{
  draft: ActivityDraft | null
  saveError?: string | null
  createError?: string | null
  createStatus?: 'idle' | 'creating' | 'created' | 'error' | 'unsupported'
  createDisabledReason?: string | null
}>()

const emit = defineEmits<{
  patch: [patch: Partial<ActivityDraft['snapshot']>]
  save: []
  restore: [versionId: string, confirmed: boolean]
  createActivity: []
}>()

const restoreTarget = ref<string | null>(null)

const statusLabel = computed(() => {
  const d = props.draft
  if (!d) return ''
  if (d.status === 'saving') return '保存中…'
  if (d.status === 'failed') return '保存失败'
  if (d.dirty) return '有未保存修改'
  if (d.status === 'saved') return '已保存'
  return '私人草案'
})

function requestRestore(versionId: string): void {
  restoreTarget.value = versionId
}

function confirmRestore(): void {
  if (!restoreTarget.value) return
  emit('restore', restoreTarget.value, true)
  restoreTarget.value = null
}
</script>

<template>
  <section class="draft-panel" aria-label="活动草案">
    <template v-if="draft">
      <header>
        <div>
          <h2>活动草案</h2>
          <p>
            <span class="pill">私人草案</span>
            <span class="status" data-testid="draft-save-status">{{ statusLabel }}</span>
            <span v-if="draft.currentVersionId" class="ver">{{ draft.currentVersionId }}</span>
          </p>
        </div>
      </header>

      <div class="scroll">
        <label>
          标题
          <input
            data-testid="draft-title"
            :value="draft.snapshot.title"
            @input="emit('patch', { title: ($event.target as HTMLInputElement).value })"
          />
        </label>
        <div class="meta">
          <label>
            类型
            <input
              :value="draft.snapshot.activityType"
              @input="emit('patch', { activityType: ($event.target as HTMLInputElement).value })"
            />
          </label>
          <label>
            形式
            <input
              :value="draft.snapshot.format"
              @input="emit('patch', { format: ($event.target as HTMLInputElement).value })"
            />
          </label>
          <label>
            时长
            <input
              :value="draft.snapshot.durationLabel"
              @input="emit('patch', { durationLabel: ($event.target as HTMLInputElement).value })"
            />
          </label>
          <label>
            时间
            <input
              :value="draft.snapshot.timeNote"
              @input="emit('patch', { timeNote: ($event.target as HTMLInputElement).value })"
            />
          </label>
        </div>
        <p class="field-label">参与者</p>
        <div class="chips">
          <span v-for="p in draft.snapshot.participants" :key="p.id">{{ p.name }}</span>
        </div>
        <label>
          这次想聊什么
          <textarea
            rows="3"
            :value="draft.snapshot.purpose"
            @input="emit('patch', { purpose: ($event.target as HTMLTextAreaElement).value })"
          />
        </label>
        <label>
          讨论大纲
          <textarea
            rows="4"
            :value="draft.snapshot.agenda"
            @input="emit('patch', { agenda: ($event.target as HTMLTextAreaElement).value })"
          />
        </label>
        <label>
          会前准备
          <textarea
            rows="3"
            :value="draft.snapshot.preparations"
            @input="emit('patch', { preparations: ($event.target as HTMLTextAreaElement).value })"
          />
        </label>

        <div class="versions">
          <p class="field-label">版本</p>
          <ul>
            <li v-for="version in draft.versions" :key="version.id">
              <button type="button" @click="requestRestore(version.id)">
                {{ version.id }} · {{ version.summary }}
              </button>
            </li>
          </ul>
        </div>
        <p v-if="saveError" class="err" data-testid="draft-save-error">{{ saveError }}</p>
        <p v-if="createError" class="err" data-testid="draft-create-error">{{ createError }}</p>
        <p v-if="createStatus === 'created'" class="ok">已创建 Fixture 演示活动（非真实服务成功）</p>
      </div>

      <footer>
        <AppButton
          variant="secondary"
          :loading="draft.status === 'saving'"
          data-testid="draft-save"
          @click="emit('save')"
        >
          保存草案
        </AppButton>
        <AppButton
          data-testid="draft-create-activity"
          :loading="createStatus === 'creating'"
          :disabled="Boolean(createDisabledReason)"
          :title="createDisabledReason ?? '创建共享活动'"
          @click="emit('createActivity')"
        >
          创建活动
        </AppButton>
      </footer>
    </template>
    <p v-else class="empty">当前会话没有草案。发送消息获取结构化建议后可在此编辑。</p>

    <AppDialog
      :open="Boolean(restoreTarget)"
      title="恢复历史版本"
      @close="restoreTarget = null"
    >
      <p>恢复将覆盖当前编辑内容，需你确认后才会写入。不会静默覆盖。</p>
      <template #footer>
        <AppButton variant="secondary" @click="restoreTarget = null">取消</AppButton>
        <AppButton data-testid="confirm-restore" @click="confirmRestore">确认恢复</AppButton>
      </template>
    </AppDialog>
  </section>
</template>

<style scoped>
.draft-panel {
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
  align-items: center;
  flex-wrap: wrap;
  font-size: 12px;
  color: var(--ds-color-muted);
}
.pill,
.status,
.ver {
  border-radius: 999px;
  padding: 2px 8px;
  background: #eef2f8;
}
.status {
  background: #e8f6ee;
  color: #1f7a5c;
}
.scroll {
  flex: 1;
  overflow: auto;
  padding: 12px 16px 16px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
label {
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  color: var(--ds-color-muted);
}
input,
textarea {
  border: 1px solid var(--ds-color-border);
  border-radius: 10px;
  padding: 8px 10px;
  font: inherit;
  color: var(--ds-color-ink);
  resize: vertical;
}
.meta {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}
.field-label {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--ds-color-muted);
}
.chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.chips span {
  background: #edf4ff;
  color: #2766c9;
  border-radius: 999px;
  padding: 4px 10px;
  font-size: 12px;
}
.versions ul {
  list-style: none;
  margin: 0;
  padding: 0;
}
.versions button {
  width: 100%;
  text-align: left;
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 8px;
  padding: 8px 10px;
  margin-bottom: 6px;
  cursor: pointer;
  font-size: 12px;
}
footer {
  display: flex;
  gap: 8px;
  justify-content: flex-end;
  padding: 12px 16px;
  border-top: 1px solid var(--ds-color-border);
  background: #fff;
}
.err {
  color: var(--ds-color-danger);
  font-size: 13px;
}
.ok {
  color: var(--ds-color-success);
  font-size: 13px;
}
.empty {
  padding: 24px 16px;
  color: var(--ds-color-muted);
}
</style>
