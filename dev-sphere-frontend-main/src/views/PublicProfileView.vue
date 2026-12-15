<script setup lang="ts">
import { computed, onMounted, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import ProfileIdentity from '../components/social/ProfileIdentity.vue'
import ProfileStories from '../components/social/ProfileStories.vue'
import AppState from '../components/ui/AppState.vue'
import type { ProfileHint } from '../features/social/types'
import { useSocialStore } from '../stores/socialStore'

const route = useRoute()
const router = useRouter()
const social = useSocialStore()
const userId = computed(() => String(route.params.userId ?? ''))
/** Name/avatar handed over by the entry point (e.g. a chat message avatar). */
const hint = computed<ProfileHint>(() => ({
  name: typeof route.query.name === 'string' ? route.query.name : undefined,
  avatar: typeof route.query.avatar === 'string' ? route.query.avatar : undefined
}))

watch([userId, hint], ([id, value]) => {
  if (id) void social.loadProfile(id, value)
}, { immediate: true })

onMounted(() => {
  if (!social.people.length) void social.loadDiscover()
})

async function contact(): Promise<void> {
  const roomId = await social.tryContact(userId.value)
  if (roomId) {
    await router.push(`/chat/${roomId}`)
    return
  }
}

async function apply(): Promise<void> {
  await social.applyThenExplain(userId.value)
}

/** Entered from chat/contacts → go back there; opened directly → fall back to discover. */
function goBack(): void {
  if (window.history.length > 1) router.back()
  else void router.push('/discover')
}
</script>

<template>
  <div class="page-profile">
    <button type="button" class="back" @click="goBack">返回</button>
    <AppState v-if="social.profileStatus === 'loading'" status="loading" title="正在加载公开主页" />
    <AppState
      v-else-if="social.profileStatus === 'missing'"
      status="empty"
      title="找不到这个人"
      :description="social.profileError ?? ''"
    />
    <AppState
      v-else-if="social.profileStatus === 'error'"
      status="error"
      title="资料加载失败"
      :description="social.profileError ?? ''"
      @retry="social.loadProfile(userId)"
    />
    <div v-else-if="social.profile" class="layout">
      <ProfileIdentity
        :profile="social.profile"
        :contact-hint="social.contactHint"
        :fixture-label="social.profileLabel"
        @contact="contact"
        @host="router.push(`/people/${userId}/host`)"
        @manage="router.push('/settings')"
      />
      <ProfileStories :profile="social.profile" />
    </div>
    <p v-if="social.contactHint && social.profile && !social.profile.isSelf" class="apply">
      <button type="button" @click="apply">发送好友申请</button>
    </p>
  </div>
</template>

<style scoped>
.page-profile { overflow: auto; height: 100%; padding-bottom: 24px; }
.back {
  border: 0;
  background: none;
  color: #2766c9;
  cursor: pointer;
  padding: 0 0 12px;
}
.layout { display: flex; gap: 28px; align-items: flex-start; }
.apply { font-size: 13px; }
.apply button {
  border: 0;
  background: none;
  color: #2766c9;
  cursor: pointer;
}
@media (max-width: 1280px) {
  .layout { flex-direction: column; }
}
</style>
