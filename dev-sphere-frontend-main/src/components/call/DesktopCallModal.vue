<script setup lang="ts">
/**
 * Desktop-native call overlay.
 *
 * The web build reuses the Tailwind `CallModal`; the desktop stylesheet has no
 * Tailwind layer, so this component owns its own scoped CSS and only relies on
 * `callStore` + `WebRTCService`.
 */
import { computed, onUnmounted, ref, watch, type Directive } from 'vue'
import { useCallStore, type CallEndReason } from '../../stores/callStore'
import webRTCService from '../../services/WebRTCService'

const callStore = useCallStore()

const active = computed(() => callStore.callState !== 'idle')
const isIncoming = computed(() => callStore.callState === 'incoming')
const isVideo = computed(() => callStore.callType === 'video')
const isGroup = computed(() => callStore.callMode === 'group')

/** Bind a MediaStream to <video>/<audio> without Vue template support for srcObject. */
const vStream: Directive<HTMLMediaElement, MediaStream | null> = {
  mounted(el, binding) {
    applyStream(el, binding.value)
  },
  updated(el, binding) {
    if (el.srcObject !== binding.value) applyStream(el, binding.value)
  },
  unmounted(el) {
    el.srcObject = null
  }
}

function applyStream(el: HTMLMediaElement, stream: MediaStream | null): void {
  el.srcObject = stream ?? null
  if (stream) void el.play().catch(() => undefined)
}

const remoteStream = computed(() => webRTCService.remoteStream.value)
const localStream = computed(() => webRTCService.localStream.value)

const groupTiles = computed(() => {
  const streams = webRTCService.remoteStreams.value
  const tiles: Array<{ id: string; name: string; avatar: string; stream: MediaStream | null }> = []
  callStore.participants.forEach((participant, id) => {
    tiles.push({
      id,
      name: participant.name || id,
      avatar: participant.avatar || '',
      stream: streams.get(id) ?? null
    })
  })
  streams.forEach((stream, id) => {
    if (!callStore.participants.has(id)) {
      tiles.push({ id, name: id, avatar: '', stream })
    }
  })
  return tiles
})

const END_REASON_TEXT: Record<CallEndReason, string> = {
  COMPLETED: '通话已结束',
  CANCELLED: '已取消',
  REJECTED: '已拒绝',
  MISSED: '无人接听',
  BUSY: '对方忙线',
  FAILED: '通话失败',
  LOST: '连接已中断'
}

const duration = ref('00:00')
let timer: ReturnType<typeof setInterval> | null = null

function stopTimer(): void {
  if (timer) clearInterval(timer)
  timer = null
}

function tick(): void {
  const startedAt = callStore.startTime
  if (!startedAt) {
    duration.value = '00:00'
    return
  }
  const diff = Math.max(0, Math.floor((Date.now() - startedAt.getTime()) / 1000))
  const hours = Math.floor(diff / 3600)
  const mins = Math.floor((diff % 3600) / 60).toString().padStart(2, '0')
  const secs = (diff % 60).toString().padStart(2, '0')
  duration.value = hours > 0 ? `${hours}:${mins}:${secs}` : `${mins}:${secs}`
}

watch(
  () => callStore.startTime,
  (startedAt) => {
    stopTimer()
    if (!startedAt) {
      duration.value = '00:00'
      return
    }
    tick()
    timer = setInterval(tick, 1000)
  },
  { immediate: true }
)

onUnmounted(stopTimer)

const title = computed(() => {
  if (isGroup.value) {
    return callStore.remoteUserInfo?.name || '群聊通话'
  }
  return callStore.remoteUserInfo?.name || '通话'
})

const statusText = computed(() => {
  switch (callStore.callState) {
    case 'incoming':
      return isVideo.value ? '邀请你视频通话…' : '邀请你语音通话…'
    case 'calling':
      return isGroup.value ? '正在邀请成员加入…' : '正在等待对方接听…'
    case 'connected':
      return duration.value
    case 'ended':
      return callStore.endReason ? END_REASON_TEXT[callStore.endReason] : '通话已结束'
    default:
      return ''
  }
})

const initial = computed(() => (title.value || '?').trim().slice(0, 1).toUpperCase())

function onAccept(): void {
  void webRTCService.acceptCall()
}

function onReject(): void {
  void webRTCService.rejectCall()
}

function onHangup(): void {
  void webRTCService.hangup()
}

function onToggleMute(): void {
  webRTCService.toggleMute()
}

function onToggleVideo(): void {
  webRTCService.toggleVideo()
}

function onSwitchCamera(): void {
  void webRTCService.switchCamera()
}
</script>

<template>
  <Teleport to="body">
    <div v-if="active" class="call-overlay" role="dialog" aria-modal="true" aria-label="音视频通话">
      <!-- Stage -->
      <div class="call-stage">
        <template v-if="isGroup">
          <div class="call-grid" :class="{ 'is-single': groupTiles.length <= 1 && isVideo }">
            <div v-for="tile in groupTiles" :key="tile.id" class="call-tile">
              <video
                v-if="isVideo && tile.stream"
                v-stream="tile.stream"
                class="call-tile__video"
                autoplay
                playsinline
              />
              <div v-else class="call-tile__placeholder">
                <span class="call-avatar">{{ (tile.name || '?').slice(0, 1).toUpperCase() }}</span>
              </div>
              <span class="call-tile__name">{{ tile.name }}</span>
              <audio v-if="!isVideo && tile.stream" v-stream="tile.stream" autoplay />
            </div>
            <p v-if="!groupTiles.length" class="call-hint">等待成员加入…</p>
          </div>
        </template>

        <template v-else>
          <video
            v-if="isVideo && remoteStream"
            v-stream="remoteStream"
            class="call-remote"
            autoplay
            playsinline
          />
          <div v-else class="call-placeholder">
            <span class="call-avatar">{{ initial }}</span>
            <p class="call-hint">
              {{ isVideo ? '等待对方开启摄像头…' : '语音通话中' }}
            </p>
          </div>
          <!-- Audio-only calls still need the remote stream element. -->
          <audio v-if="!isVideo && remoteStream" v-stream="remoteStream" autoplay />
        </template>

        <!-- Local preview -->
        <div
          v-if="isVideo && (callStore.callState === 'connected' || callStore.callState === 'calling')"
          class="call-local"
        >
          <video v-if="callStore.isCameraOn && localStream" v-stream="localStream" autoplay playsinline muted />
          <div v-else class="call-local__off">摄像头已关闭</div>
        </div>
      </div>

      <!-- Header -->
      <header class="call-header">
        <div class="call-identity">
          <h2>{{ title }}</h2>
          <p>{{ statusText }}</p>
        </div>
        <span v-if="isGroup" class="call-badge">{{ groupTiles.length + 1 }} 人</span>
      </header>

      <!-- Controls -->
      <footer class="call-controls">
        <template v-if="isIncoming">
          <button type="button" class="call-btn is-danger" @click="onReject">
            <svg class="call-btn__glyph" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18" /></svg>
            <span class="call-btn__label">拒绝</span>
          </button>
          <button type="button" class="call-btn is-accept" @click="onAccept">
            <svg class="call-btn__glyph" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7 12.8 12.8 0 0 0 .7 2.8 2 2 0 0 1-.5 2.1L8.1 9.9a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4 12.8 12.8 0 0 0 2.8.7 2 2 0 0 1 1.7 2z" /></svg>
            <span class="call-btn__label">接听</span>
          </button>
        </template>
        <template v-else>
          <button
            type="button"
            class="call-btn"
            :class="{ 'is-on': callStore.isMuted }"
            :title="callStore.isMuted ? '取消静音' : '静音'"
            @click="onToggleMute"
          >
            <svg class="call-btn__glyph" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M12 2a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z" />
              <path d="M19 10v1a7 7 0 0 1-14 0v-1" />
              <path d="M12 18v4M8 22h8" />
              <path v-if="callStore.isMuted" d="M3 3l18 18" />
            </svg>
            <span class="call-btn__label">{{ callStore.isMuted ? '已静音' : '静音' }}</span>
          </button>
          <button
            v-if="isVideo"
            type="button"
            class="call-btn"
            :class="{ 'is-on': !callStore.isCameraOn }"
            :title="callStore.isCameraOn ? '关闭摄像头' : '开启摄像头'"
            @click="onToggleVideo"
          >
            <svg class="call-btn__glyph" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M23 7l-7 5 7 5V7z" />
              <rect x="1" y="5" width="15" height="14" rx="2" ry="2" />
              <path v-if="!callStore.isCameraOn" d="M2 2l20 20" />
            </svg>
            <span class="call-btn__label">{{ callStore.isCameraOn ? '关摄像头' : '开摄像头' }}</span>
          </button>
          <button
            v-if="isVideo"
            type="button"
            class="call-btn"
            title="切换摄像头"
            @click="onSwitchCamera"
          >
            <svg class="call-btn__glyph" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
              <path d="M21 12a9 9 0 1 1-3-6.7" />
              <path d="M21 3v6h-6" />
            </svg>
            <span class="call-btn__label">切换</span>
          </button>
          <button type="button" class="call-btn is-danger" @click="onHangup">
            <svg class="call-btn__glyph" width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <path d="M10.7 13.3a16 16 0 0 0 3.4 2.6l1.3-1.3a2 2 0 0 1 2.1-.4 12.8 12.8 0 0 0 2.8.7 2 2 0 0 1 1.7 2v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.4 19.4 0 0 1-3.3-2.7m-2.7-3.3A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7 12.8 12.8 0 0 0 .7 2.8 2 2 0 0 1-.5 2.1L8.1 9.9" />
              <path d="M22 2L2 22" />
            </svg>
            <span class="call-btn__label">挂断</span>
          </button>
        </template>
      </footer>
    </div>
  </Teleport>
</template>

<style scoped>
.call-overlay {
  position: fixed;
  inset: 0;
  z-index: 2000;
  display: flex;
  flex-direction: column;
  background: radial-gradient(circle at 50% 0%, #1e293b 0%, #0b1220 60%, #05080f 100%);
  color: #f8fafc;
  font-family: inherit;
  animation: call-fade 0.18s ease-out;
}

@keyframes call-fade {
  from {
    opacity: 0;
  }
  to {
    opacity: 1;
  }
}

.call-stage {
  position: relative;
  flex: 1;
  min-height: 0;
  display: grid;
  place-items: center;
  overflow: hidden;
}

.call-remote {
  width: 100%;
  height: 100%;
  object-fit: contain;
  background: #05080f;
}

.call-placeholder {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
}

.call-avatar {
  display: grid;
  place-items: center;
  width: 108px;
  height: 108px;
  border-radius: 50%;
  background: linear-gradient(140deg, #334155, #1e293b);
  color: #e2e8f0;
  font-size: 40px;
  font-weight: 600;
  box-shadow: 0 0 0 1px rgb(255 255 255 / 8%), 0 18px 40px rgb(0 0 0 / 45%);
}

.call-hint {
  margin: 0;
  color: rgb(226 232 240 / 62%);
  font-size: 14px;
}

.call-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
  gap: 12px;
  width: 100%;
  height: 100%;
  padding: 16px;
  align-content: center;
}

.call-grid.is-single {
  grid-template-columns: minmax(0, 1fr);
}

.call-tile {
  position: relative;
  border-radius: 14px;
  overflow: hidden;
  background: #111827;
  min-height: 180px;
  display: grid;
  place-items: center;
}

.call-tile__video {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.call-tile__placeholder {
  display: grid;
  place-items: center;
}

.call-tile__placeholder .call-avatar {
  width: 72px;
  height: 72px;
  font-size: 26px;
}

.call-tile__name {
  position: absolute;
  left: 10px;
  bottom: 8px;
  font-size: 12px;
  color: rgb(255 255 255 / 78%);
  background: rgb(0 0 0 / 42%);
  padding: 2px 8px;
  border-radius: 999px;
}

.call-local {
  position: absolute;
  right: 20px;
  bottom: 20px;
  width: 176px;
  height: 118px;
  border-radius: 12px;
  overflow: hidden;
  background: #0f172a;
  box-shadow: 0 0 0 1px rgb(255 255 255 / 12%), 0 16px 32px rgb(0 0 0 / 45%);
}

.call-local video {
  width: 100%;
  height: 100%;
  object-fit: cover;
  transform: scaleX(-1);
}

.call-local__off {
  display: grid;
  place-items: center;
  height: 100%;
  color: rgb(226 232 240 / 55%);
  font-size: 12px;
}

.call-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 18px 28px;
}

.call-identity h2 {
  margin: 0;
  font-size: 20px;
  font-weight: 600;
  letter-spacing: 0.01em;
}

.call-identity p {
  margin: 4px 0 0;
  font-size: 13px;
  color: rgb(226 232 240 / 68%);
  font-variant-numeric: tabular-nums;
}

.call-badge {
  flex-shrink: 0;
  padding: 3px 10px;
  border-radius: 999px;
  background: rgb(255 255 255 / 10%);
  font-size: 12px;
  color: rgb(226 232 240 / 82%);
}

.call-controls {
  display: flex;
  align-items: flex-start;
  justify-content: center;
  gap: 28px;
  padding: 0 24px 34px;
}

.call-btn {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  border: 1px solid rgb(255 255 255 / 12%);
  background: rgb(255 255 255 / 8%);
  color: #e2e8f0;
  border-radius: 16px;
  padding: 12px 18px;
  min-width: 78px;
  cursor: pointer;
  transition: background-color 0.15s ease, transform 0.15s ease;
}

.call-btn:hover {
  background: rgb(255 255 255 / 16%);
}

.call-btn:active {
  transform: scale(0.97);
}

.call-btn.is-on {
  background: #f8fafc;
  color: #0f172a;
}

.call-btn.is-danger {
  background: #e11d48;
  border-color: #e11d48;
  color: #fff;
}

.call-btn.is-danger:hover {
  background: #be123c;
}

.call-btn.is-accept {
  background: #059669;
  border-color: #059669;
  color: #fff;
}

.call-btn.is-accept:hover {
  background: #047857;
}

.call-btn__glyph {
  display: block;
  flex-shrink: 0;
}

.call-btn__label {
  font-size: 12px;
  color: inherit;
  opacity: 0.85;
}
</style>
