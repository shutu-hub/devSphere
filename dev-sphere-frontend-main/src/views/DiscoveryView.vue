<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import DiscoveryFilters from '../components/social/DiscoveryFilters.vue'
import PeopleStarMap from '../components/social/PeopleStarMap.vue'
import PersonPreview from '../components/social/PersonPreview.vue'
import AppState from '../components/ui/AppState.vue'
import { useSocialStore } from '../stores/socialStore'

const social = useSocialStore()
const router = useRouter()
const mapMode = ref<'map' | 'list'>('map')

onMounted(() => {
  void social.loadDiscover()
})
</script>

<template>
  <div class="page-discover">
    <DiscoveryFilters
      :model-value="social.filters"
      :label="social.discoverLabel"
      @update:model-value="social.setFilters($event)"
      @reset="social.resetFilters()"
    />
    <AppState
      v-if="social.discoverStatus === 'loading'"
      status="loading"
      title="正在加载发现"
      description="请稍候"
    />
    <AppState
      v-else-if="social.discoverStatus === 'error'"
      status="error"
      title="发现不可用"
      :description="social.discoverError ?? ''"
      @retry="social.loadDiscover()"
    />
    <AppState
      v-else-if="social.discoverStatus === 'empty' || !social.visiblePeople.length"
      status="empty"
      title="没有符合筛选的人"
      description="试试清除筛选，或换一个意图。"
    />
    <div v-else class="body">
      <PeopleStarMap
        :people="social.visiblePeople"
        :selected-user-id="social.selectedPerson?.userId ?? null"
        :mode="mapMode"
        @update:mode="mapMode = $event"
        @select="social.selectPerson"
      />
      <PersonPreview
        :person="social.selectedPerson"
        :fixture-label="social.discoverLabel"
        @profile="router.push(`/people/${$event}`)"
        @experience="router.push(`/experiences/${$event}`)"
      />
    </div>
    <section class="activities" aria-label="一起做点什么">
      <h2>一起做点什么</h2>
      <div class="cards">
        <article>
          <img src="/design-assets/social/photo-lake.svg" alt="西湖边的慢拍散步" />
          <div>
            <h3>西湖边的慢拍散步</h3>
            <p>周六 14:30 · 4 人小组 · 演示入口</p>
            <button type="button" @click="router.push('/experiences/exp-weekend-photo')">查看怎么玩</button>
          </div>
        </article>
        <article>
          <img src="/design-assets/social/photo-alley.svg" alt="带一张照片来聊天" />
          <div>
            <h3>带一张照片来聊天</h3>
            <p>线上 · 约 20 分钟 · 演示入口</p>
            <button type="button" @click="router.push('/experiences/exp-weekend-photo')">看看怎么玩</button>
          </div>
        </article>
      </div>
    </section>
  </div>
</template>

<style scoped>
.page-discover {
  display: grid;
  grid-template-rows: auto minmax(360px, 1fr) auto;
  gap: 16px;
  min-height: 0;
  height: 100%;
  overflow: auto;
}
.body {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 320px;
  gap: 16px;
  min-height: 0;
}
.activities h2 { margin: 0 0 10px; font-size: 16px; }
.cards { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.cards article {
  display: flex;
  gap: 12px;
  background: #fff;
  border: 1px solid var(--ds-color-border);
  border-radius: 12px;
  padding: 10px;
}
.cards img { width: 120px; height: 80px; object-fit: cover; border-radius: 8px; }
.cards h3 { margin: 0 0 4px; font-size: 14px; }
.cards p { margin: 0; font-size: 12px; color: var(--ds-color-muted); }
.cards button {
  margin-top: 6px;
  border: 0;
  background: none;
  color: #2766c9;
  cursor: pointer;
  padding: 0;
}
@media (max-width: 1280px) {
  .page-discover { grid-template-rows: auto auto auto; }
  .body, .cards { grid-template-columns: 1fr; }
}
</style>
