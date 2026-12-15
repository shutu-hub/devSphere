<script setup lang="ts">
import { computed, onMounted, onUnmounted, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import ExperienceStage from '../components/social/ExperienceStage.vue'
import MessageTimeline from '../components/chat/MessageTimeline.vue'
import MessageComposer from '../components/chat/MessageComposer.vue'
import AppState from '../components/ui/AppState.vue'
import { useExperienceStore } from '../stores/experienceStore'
import { useSessionStore } from '../stores/sessionStore'
import type { MessageContent } from '../features/im/types'

const route = useRoute()
const router = useRouter()
const experience = useExperienceStore()
const session = useSessionStore()
const experienceId = computed(() => String(route.params.experienceId ?? ''))
const selfId = computed(() => session.snapshot.user?.id ?? '10001')
const composerRoom = computed(() =>
  experience.record?.bothJoined ? `experience:${experience.record.id}` : null
)

watch(experienceId, (id) => {
  if (id) void experience.load(id)
}, { immediate: true })

onMounted(() => {
  if (experienceId.value) void experience.load(experienceId.value)
})

onUnmounted(() => experience.leave())

function onSend(content: MessageContent): void {
  if (content.kind === 'text') experience.sendLocal(content.text)
}

async function continueChat(): Promise<void> {
  const roomId = await experience.continuePrivateChat()
  if (roomId) await router.push(`/chat/${roomId}`)
}
</script>

<template>
  <div class="page-exp">
    <AppState v-if="experience.status === 'loading'" status="loading" title="正在打开共同体验" />
    <AppState
      v-else-if="experience.status === 'error' && !experience.record"
      status="error"
      :title="experience.error ?? '体验不可用'"
      @retry="experience.load(experienceId)"
    />
    <div v-else-if="experience.record" class="layout">
      <div class="main">
        <p v-if="experience.label" class="fixture">{{ experience.label }} · 阶段以服务确认为准</p>
        <ExperienceStage
          :record="experience.record"
          @join="experience.join()"
          @advance="experience.advance($event)"
        />
        <p v-if="experience.error" class="err">{{ experience.error }}</p>
      </div>
      <aside>
        <header>
          <h2>体验中的聊天</h2>
          <p>{{ experience.record.bothJoined ? '双方已加入' : '等待对方加入' }}</p>
        </header>
        <MessageTimeline
          :room-id="null"
          :self-id="selfId"
          :messages="experience.messages"
        />
        <MessageComposer :room-id="composerRoom" @send="onSend" />
        <button
          type="button"
          class="link"
          :disabled="experience.record.stage !== 'chat'"
          :title="
            experience.record.stage !== 'chat'
              ? '完成「聊彼此」阶段后可用'
              : '体验结束后继续私聊'
          "
          @click="continueChat"
        >
          体验结束后继续私聊
        </button>
      </aside>
    </div>
  </div>
</template>

<style scoped>
.page-exp { height: 100%; min-height: 0; overflow: auto; }
.layout { display: flex; gap: 16px; min-height: 0; height: 100%; }
.main { flex: 1; min-width: 0; }
aside {
  width: 340px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: #fff;
  border: 1px solid var(--ds-color-border);
  border-radius: 14px;
  overflow: hidden;
}
aside header { padding: 12px 14px; border-bottom: 1px solid var(--ds-color-border); }
h2 { margin: 0; font-size: 15px; }
aside header p { margin: 4px 0 0; font-size: 12px; color: var(--ds-color-muted); }
.fixture { color: #8a5a00; font-size: 12px; }
.err { color: var(--ds-color-danger); font-size: 13px; }
.link {
  border: 0;
  background: none;
  color: #2766c9;
  cursor: pointer;
  padding: 8px 14px 12px;
  text-align: left;
}
@media (max-width: 1280px) {
  .layout { flex-direction: column; }
  aside { width: 100%; min-height: 360px; }
}
</style>
