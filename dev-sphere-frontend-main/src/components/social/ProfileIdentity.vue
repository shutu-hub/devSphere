<script setup lang="ts">
import { computed } from 'vue'
import type { PublicProfile } from '../../features/social/types'
import AppAvatar from '../ui/AppAvatar.vue'
import AppButton from '../ui/AppButton.vue'

const props = defineProps<{
  profile: PublicProfile
  contactHint?: string | null
  fixtureLabel?: string | null
}>()

const emit = defineEmits<{
  contact: []
  host: []
  manage: []
}>()

const coverSrc = computed(() => props.profile.coverUrl || props.profile.avatarUrl)
/** Real IM account (auth user detail) rather than a curated social profile. */
const isRealUser = computed(() => Boolean(props.profile.username))

const metaLine = computed(() => {
  const parts: string[] = []
  if (props.profile.age > 0) parts.push(`${props.profile.age}岁`)
  if (props.profile.city) parts.push(props.profile.city)
  if (props.profile.gender === 1) parts.push('男')
  else if (props.profile.gender === 2) parts.push('女')
  return parts.join(' · ')
})

const accountLabel = computed(() => props.profile.username || props.profile.userId)
</script>

<template>
  <aside class="identity">
    <img v-if="coverSrc" class="cover" :src="coverSrc" :alt="profile.name" />
    <div v-else class="cover cover--empty">
      <AppAvatar :name="profile.name || profile.userId" :size="96" />
    </div>
    <h1>{{ profile.name || profile.userId }}</h1>
    <p v-if="metaLine" class="meta">{{ metaLine }}</p>
    <p class="meta">账号 {{ accountLabel }}</p>
    <p v-if="profile.bio" class="bio">{{ profile.bio }}</p>
    <div v-if="profile.tags.length" class="tags">
      <span v-for="tag in profile.tags" :key="tag">{{ tag }}</span>
    </div>
    <p v-if="profile.audio.available" class="audio">
      听她的声音 {{ profile.audio.durationLabel }}
    </p>
    <p v-if="fixtureLabel" class="fixture">{{ fixtureLabel }}</p>
    <AppButton v-if="profile.isSelf" variant="secondary" @click="emit('manage')">管理我的公开资料</AppButton>
    <template v-else>
      <AppButton @click="emit('contact')">{{ isRealUser ? '发消息' : '发起认识' }}</AppButton>
      <AppButton v-if="!isRealUser" variant="secondary" @click="emit('host')">和她的 AI 分身聊聊</AppButton>
      <p v-if="contactHint" class="hint">{{ contactHint }}</p>
    </template>
  </aside>
</template>

<style scoped>
.identity {
  width: 300px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.cover {
  width: 100%;
  aspect-ratio: 3 / 4;
  object-fit: cover;
  object-position: center 20%;
  border-radius: 16px;
  background: #e8eef6;
}
.cover--empty {
  display: grid;
  place-items: center;
  aspect-ratio: 3 / 4;
  background: #eef2f8;
}
h1 { margin: 0; font-size: 26px; }
.meta, .hint, .fixture { margin: 0; font-size: 12px; color: var(--ds-color-muted); }
.bio { margin: 0; line-height: 1.6; }
.tags { display: flex; flex-wrap: wrap; gap: 6px; }
.tags span { background: #eef2f8; border-radius: 999px; padding: 4px 8px; font-size: 12px; }
.audio {
  margin: 0;
  padding: 10px 12px;
  border-radius: 10px;
  background: #edf4ff;
  color: #2766c9;
  font-size: 13px;
}
.audio[data-available='false'] { background: #eef2f8; color: var(--ds-color-muted); }
@media (max-width: 1280px) {
  .identity { width: 100%; }
}
</style>
