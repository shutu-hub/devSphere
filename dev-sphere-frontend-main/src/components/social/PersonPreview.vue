<script setup lang="ts">
import type { DiscoveryPerson } from '../../features/social/types'
import AppButton from '../ui/AppButton.vue'

defineProps<{
  person: DiscoveryPerson | null
  fixtureLabel?: string | null
}>()

const emit = defineEmits<{
  profile: [userId: string]
  experience: [experienceId: string]
}>()
</script>

<template>
  <aside v-if="person && !person.node.isSelf" class="preview" :aria-label="`${person.name} 预览`">
    <img class="photo" :src="person.photoUrl" :alt="person.name" />
    <h2>{{ person.name }}</h2>
    <p class="meta">{{ person.age }}岁 · {{ person.city }}</p>
    <p class="bio">{{ person.bio }}</p>
    <div class="tags">
      <span v-for="tag in person.tags" :key="tag">{{ tag }}</span>
    </div>
    <div class="reason">
      <p class="reason__label">为什么出现在这里</p>
      <p>{{ person.reason }}</p>
      <p class="hint">{{ fixtureLabel ? `${fixtureLabel}：推荐服务未接入` : '推荐服务未接入' }}</p>
    </div>
    <div class="actions">
      <AppButton @click="emit('profile', person.userId)">查看主页</AppButton>
      <AppButton
        variant="secondary"
        :disabled="!person.experienceId"
        @click="person.experienceId && emit('experience', person.experienceId)"
      >
        一起分享照片
      </AppButton>
    </div>
  </aside>
  <aside v-else class="preview muted">
    <p>在星图或列表中选择一个人，查看介绍理由和入口。</p>
  </aside>
</template>

<style scoped>
.preview {
  width: 100%;
  max-width: 320px;
  justify-self: end;
  background: #fff;
  border: 1px solid var(--ds-color-border);
  border-radius: 16px;
  padding: 16px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-height: 0;
  overflow: auto;
}
.preview.muted { color: var(--ds-color-muted); }
.photo {
  width: 100%;
  height: 210px;
  object-fit: cover;
  object-position: center 30%;
  border-radius: 12px;
  background: #e8eef6;
}
h2 { margin: 8px 0 0; font-size: 20px; }
.meta, .hint { margin: 0; color: var(--ds-color-muted); font-size: 12px; }
.bio { margin: 0; line-height: 1.55; }
.tags { display: flex; flex-wrap: wrap; gap: 6px; }
.tags span {
  background: #eef2f8;
  border-radius: 999px;
  padding: 4px 8px;
  font-size: 12px;
}
.reason {
  background: #f5f8fd;
  border-radius: 10px;
  padding: 10px;
  font-size: 13px;
}
.reason__label { margin: 0 0 4px; color: #2766c9; font-weight: 600; }
.reason p { margin: 0; }
.actions { display: grid; gap: 8px; margin-top: auto; }
@media (max-width: 1440px) {
  .preview { width: 280px; }
}
@media (max-width: 1280px) {
  .preview { width: 100%; }
}
</style>
