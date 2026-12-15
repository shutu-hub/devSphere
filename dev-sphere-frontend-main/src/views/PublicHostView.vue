<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import HostConversation from '../components/social/HostConversation.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppState from '../components/ui/AppState.vue'
import { FIXTURE_HOST_TOPICS } from '../features/social/fixtureData'
import { useSocialStore } from '../stores/socialStore'

const route = useRoute()
const router = useRouter()
const social = useSocialStore()
const userId = computed(() => String(route.params.userId ?? ''))
const lastPrompt = ref('为什么开始摄影？')
const activeTopic = ref(FIXTURE_HOST_TOPICS[0]?.id ?? '')

watch(
  userId,
  async (id) => {
    if (!id) return
    await social.loadProfile(id)
    const name = social.profile?.name ?? '对方'
    social.beginHost(id, name)
  },
  { immediate: true }
)

onMounted(() => {
  if (!social.people.length) void social.loadDiscover()
})

onUnmounted(() => social.leaveHost())

async function ask(text: string): Promise<void> {
  lastPrompt.value = text
  await social.askHost(userId.value, text)
}

async function contact(): Promise<void> {
  const roomId = await social.tryContact(userId.value)
  if (roomId) await router.push(`/chat/${roomId}`)
}
</script>

<template>
  <div class="page-host">
    <AppState v-if="social.profileStatus === 'loading'" status="loading" title="正在打开公开接待" />
    <AppState
      v-else-if="social.profileStatus === 'error' || social.profileStatus === 'missing'"
      status="error"
      :title="social.profileError ?? '无法打开接待'"
      @retry="social.loadProfile(userId)"
    />
    <div v-else-if="social.profile" class="layout">
      <aside>
        <button type="button" class="back" @click="router.push(`/people/${userId}`)">
          返回{{ social.profile.name }}的主页
        </button>
        <img :src="social.profile.avatarUrl" :alt="social.profile.name" />
        <h2>{{ social.profile.name }} <span>AI 分身</span></h2>
        <p>先从她分享的故事聊起。</p>
        <p class="topics-label">可以聊这些</p>
        <button
          v-for="topic in FIXTURE_HOST_TOPICS"
          :key="topic.id"
          type="button"
          :class="{ on: activeTopic === topic.id }"
          @click="activeTopic = topic.id; ask(topic.label)"
        >
          {{ topic.label }}
        </button>
        <button type="button" class="link" @click="router.push(`/people/${userId}`)">查看个人主页</button>
      </aside>
      <div class="main">
        <div class="toolbar">
          <AppButton variant="secondary" size="sm" @click="contact">联系本人</AppButton>
        </div>
        <p v-if="social.contactHint" class="hint">{{ social.contactHint }}</p>
        <HostConversation
          :host-name="social.profile.name"
          :messages="social.hostMessages"
          :follow-ups="social.hostFollowUps"
          :status="social.hostStatus"
          :error="social.hostError"
          :label="social.hostLabel"
          @ask="ask"
          @stop="social.stopHost()"
          @retry="ask(lastPrompt)"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-host { height: 100%; min-height: 0; overflow: auto; }
.layout { display: flex; gap: 24px; height: 100%; min-height: 0; }
aside {
  width: 280px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
aside img {
  width: 96px;
  height: 96px;
  border-radius: 50%;
  object-fit: cover;
}
.back, .link {
  border: 0;
  background: none;
  color: #2766c9;
  cursor: pointer;
  text-align: left;
  padding: 0;
}
h2 { margin: 8px 0 0; font-size: 20px; }
h2 span {
  margin-left: 6px;
  font-size: 12px;
  color: #2766c9;
  background: #edf4ff;
  border-radius: 999px;
  padding: 2px 8px;
}
aside > button:not(.back):not(.link) {
  border: 1px solid var(--ds-color-border);
  background: #fff;
  border-radius: 10px;
  padding: 8px 10px;
  text-align: left;
  cursor: pointer;
}
aside > button.on { background: #edf4ff; border-color: #367be8; }
.topics-label { margin: 8px 0 0; font-size: 12px; color: var(--ds-color-muted); }
.main { flex: 1; min-width: 0; display: flex; flex-direction: column; }
.toolbar { display: flex; justify-content: flex-end; }
.hint { color: var(--ds-color-muted); font-size: 13px; }
@media (max-width: 1280px) {
  .layout { flex-direction: column; }
  aside { width: 100%; }
}
</style>
