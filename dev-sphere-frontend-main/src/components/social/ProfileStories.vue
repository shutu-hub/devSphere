<script setup lang="ts">
import { computed, ref } from 'vue'
import type { PublicProfile } from '../../features/social/types'
import AppTabs from '../ui/AppTabs.vue'

const props = defineProps<{ profile: PublicProfile }>()
const tab = ref('stories')
const tabs = computed(() => [
  { id: 'stories', label: '她的故事' },
  { id: 'qa', label: '生活问答' },
  { id: 'interests', label: '共同兴趣' }
])

const emptyStories = computed(
  () => !props.profile.stories.length && !props.profile.photos.length
)
const emptyQa = computed(() => !props.profile.qa.length)
const emptyInterests = computed(() => !props.profile.interests.length)
</script>

<template>
  <section class="stories">
    <AppTabs v-model="tab" :tabs="tabs" />
    <div v-if="tab === 'stories'" class="panel">
      <article v-for="story in profile.stories" :key="story.id">
        <h2>{{ story.title }}</h2>
        <p>{{ story.body }}</p>
        <p class="src">{{ story.source }}</p>
      </article>
      <div v-if="profile.photos.length" class="photos">
        <figure v-for="photo in profile.photos" :key="photo.id">
          <img :src="photo.url" :alt="photo.caption" />
          <figcaption>{{ photo.caption }}</figcaption>
        </figure>
      </div>
      <p v-if="emptyStories" class="empty">TA 还没有公开的生活故事</p>
      <p v-else-if="profile.fragmentCount > 0" class="more">
        她还分享了 {{ profile.fragmentCount }} 个生活片段
      </p>
    </div>
    <div v-else-if="tab === 'qa'" class="panel">
      <article v-for="item in profile.qa" :key="item.id">
        <h2>{{ item.question }}</h2>
        <p>{{ item.answer }}</p>
      </article>
      <p v-if="emptyQa" class="empty">TA 还没有公开的生活问答</p>
    </div>
    <div v-else class="panel">
      <p v-for="item in profile.interests" :key="item">{{ item }}</p>
      <p v-if="emptyInterests" class="empty">TA 还没有公开的兴趣标签</p>
    </div>
  </section>
</template>

<style scoped>
.stories { min-width: 0; flex: 1; }
.panel { display: grid; gap: 16px; margin-top: 16px; }
article h2 { margin: 0 0 8px; font-size: 16px; }
article p { margin: 0; line-height: 1.7; color: #34445a; }
.src { color: var(--ds-color-muted); font-size: 12px; }
.photos {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 16px;
}
.photos img {
  width: 100%;
  aspect-ratio: 16 / 10;
  object-fit: cover;
  object-position: center 60%;
  border-radius: 12px;
  background: #e8eef6;
}
figcaption { margin-top: 6px; font-size: 13px; color: var(--ds-color-muted); }
.more, .empty { color: var(--ds-color-muted); font-size: 13px; }
@media (max-width: 1280px) {
  .photos { grid-template-columns: 1fr; }
}
</style>
