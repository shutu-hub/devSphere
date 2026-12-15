<script setup lang="ts">
import type { InvitationDeliveryResult, InvitationPreview } from '../../features/activity/types'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'

defineProps<{
  open: boolean
  preview: InvitationPreview | null
  delivery: InvitationDeliveryResult | null
  sending?: boolean
}>()

const emit = defineEmits<{
  close: []
  confirmSend: []
}>()
</script>

<template>
  <AppDialog :open="open" title="邀请预览" @close="emit('close')">
    <div v-if="preview" class="preview" data-testid="invite-preview">
      <p v-if="preview.label" class="fixture">{{ preview.label }} · 预览不会发送</p>
      <dl>
        <div>
          <dt>活动</dt>
          <dd>{{ preview.title }}</dd>
        </div>
        <div>
          <dt>时间</dt>
          <dd>{{ preview.timeLabel }}</dd>
        </div>
        <div>
          <dt>时区</dt>
          <dd>{{ preview.timezone }}</dd>
        </div>
        <div>
          <dt>收件人</dt>
          <dd>{{ preview.recipients.map((r) => r.name).join('、') }}</dd>
        </div>
        <div>
          <dt>将共享字段</dt>
          <dd>{{ preview.fieldScope.join('、') }}</dd>
        </div>
      </dl>
      <p class="body">{{ preview.body }}</p>
      <p v-if="delivery" class="delivery" data-testid="invite-delivery">
        {{ delivery.message }}
        <template v-if="!delivery.actuallySent"> · 未实际发送</template>
      </p>
    </div>
    <template #footer>
      <AppButton variant="secondary" data-testid="invite-cancel" @click="emit('close')">取消</AppButton>
      <AppButton
        data-testid="invite-confirm-send"
        :loading="sending"
        :disabled="delivery?.status === 'sent'"
        @click="emit('confirmSend')"
      >
        确认并发送
      </AppButton>
    </template>
  </AppDialog>
</template>

<style scoped>
.preview {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.fixture {
  color: #8a5a00;
  font-size: 13px;
}
dl {
  margin: 0;
  display: grid;
  gap: 8px;
}
dt {
  font-size: 12px;
  color: var(--ds-color-muted);
}
dd {
  margin: 2px 0 0;
}
.body {
  margin: 0;
  padding: 12px;
  background: #f8fafc;
  border-radius: 10px;
  line-height: 1.6;
  white-space: pre-wrap;
}
.delivery {
  color: var(--ds-color-success);
  font-size: 13px;
}
</style>
