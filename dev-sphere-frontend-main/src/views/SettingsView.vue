<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { DesktopDeviceSession } from '../../shared/contracts'
import { toErrorMessage } from '../../shared/contracts'
import { UI_ZOOM_MAX, UI_ZOOM_MIN } from '../../shared/zoom'
import {
  PERSONAL_CENTER_COPY as COPY,
  buildPersonalCenterProfile,
  routeForSection,
  sectionFromRoute,
  type PersonalCenterSection
} from '../features/settings/personalCenter'
import { getPlatform } from '../platform'
import {
  avatarUploadErrorMessage,
  uploadMyAvatar
} from '../services/desktopAvatarService'
import { useActivityStore } from '../stores/activityStore'
import { useAgentStore } from '../stores/agentStore'
import { useSessionStore } from '../stores/sessionStore'
import { useSettingsStore } from '../stores/settingsStore'
import { useUiZoomStore } from '../stores/uiZoomStore'
import { useUiStore } from '../stores/uiStore'
import AppAvatar from '../components/ui/AppAvatar.vue'
import AppButton from '../components/ui/AppButton.vue'
import AppDialog from '../components/ui/AppDialog.vue'
import AppIcon from '../components/ui/AppIcon.vue'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const settings = useSettingsStore()
const uiZoom = useUiZoomStore()
const ui = useUiStore()
const platform = getPlatform()

const section = computed(() => sectionFromRoute(route.params.section))

/** Fill missing bio/tags/city from design sample; name/avatar stay from session. */
const profile = computed(() =>
  buildPersonalCenterProfile(session.snapshot.user, settings.profileExtras, {
    useSampleFallbacks: true
  })
)

const tabs: Array<{ id: PersonalCenterSection; label: string }> = [
  { id: 'overview', label: COPY.tabs.overview },
  { id: 'profile', label: COPY.tabs.profile },
  { id: 'security', label: COPY.tabs.security },
  { id: 'notifications', label: COPY.tabs.notifications }
]

const devices = ref<DesktopDeviceSession[]>([])
const devicesError = ref<string | null>(null)
const devicesLoading = ref(false)
const revokingId = ref<string | null>(null)

const editOpen = ref(false)
const editSaving = ref(false)
const editForm = ref({
  displayName: '',
  username: '',
  bio: ''
})

const avatarInput = ref<HTMLInputElement | null>(null)
const avatarUploading = ref(false)
const previewUrl = ref<string | null>(null)
const displayAvatarUrl = computed(() => previewUrl.value || profile.value.avatarUrl)
let uploadSeq = 0
let disposed = false

function revokePreview(): void {
  if (previewUrl.value) {
    URL.revokeObjectURL(previewUrl.value)
    previewUrl.value = null
  }
}

function triggerAvatarPick(): void {
  if (avatarUploading.value) return
  avatarInput.value?.click()
}

async function onAvatarSelected(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  // Allow re-selecting the same file after success/failure.
  input.value = ''
  if (!file || avatarUploading.value || disposed) return

  const seq = ++uploadSeq
  const expectedUserId = session.snapshot.user?.id
  const expectedGeneration = session.generation
  revokePreview()
  previewUrl.value = URL.createObjectURL(file)
  avatarUploading.value = true
  try {
    await uploadMyAvatar(file)
    if (disposed || seq !== uploadSeq) return
    if (
      expectedGeneration !== session.generation ||
      (expectedUserId && session.snapshot.user?.id !== expectedUserId)
    ) {
      return
    }
    revokePreview()
    ui.pushToast(COPY.avatarUpdated, 'success')
  } catch (error) {
    if (disposed || seq !== uploadSeq) return
    revokePreview()
    ui.pushToast(avatarUploadErrorMessage(error), 'error')
  } finally {
    if (seq === uploadSeq) {
      avatarUploading.value = false
    }
  }
}

onBeforeUnmount(() => {
  disposed = true
  uploadSeq += 1
  revokePreview()
})

const metaLine = computed(() => {
  const parts = [profile.value.city, profile.value.joinedYear ? `加入 DevSphere ${profile.value.joinedYear}` : '']
    .filter(Boolean)
  return parts.join(' · ')
})

function setSection(next: PersonalCenterSection): void {
  void router.push(routeForSection(next))
}

async function logout(): Promise<void> {
  useAgentStore().clearForAccountSwitch()
  useActivityStore().clearForAccountSwitch()
  await session.logout()
}

async function loadDevices(): Promise<void> {
  if (!platform.session.listDevices) {
    devices.value = []
    return
  }
  devicesLoading.value = true
  devicesError.value = null
  try {
    devices.value = await platform.session.listDevices()
  } catch (error) {
    devicesError.value = toErrorMessage(error)
  } finally {
    devicesLoading.value = false
  }
}

async function revoke(device: DesktopDeviceSession): Promise<void> {
  if (!platform.session.revokeDevice) return
  revokingId.value = device.sessionId
  devicesError.value = null
  try {
    await platform.session.revokeDevice(device.sessionId)
    if (device.current) {
      await session.restore()
      return
    }
    await loadDevices()
  } catch (error) {
    devicesError.value = toErrorMessage(error)
  } finally {
    revokingId.value = null
  }
}

function formatTime(value?: string): string {
  if (!value) return '—'
  const ts = Date.parse(value)
  if (!Number.isFinite(ts)) return value
  return new Date(ts).toLocaleString()
}

function openPublicProfile(): void {
  const id = profile.value.id
  if (!id || id === '0') {
    ui.pushToast('暂无公开主页可预览', 'info')
    return
  }
  void router.push(`/people/${id}`)
}

function openEdit(): void {
  editForm.value = {
    displayName: profile.value.displayName,
    username: profile.value.username,
    bio: profile.value.bio
  }
  editOpen.value = true
}

async function saveEdit(): Promise<void> {
  if (editSaving.value) return
  const displayName = editForm.value.displayName.trim()
  if (!displayName) {
    ui.pushToast('姓名不能为空', 'error')
    return
  }
  editSaving.value = true
  try {
    const result = await platform.api.invoke('session.updateProfile', { displayName })
    if (result.user) {
      session.snapshot.user = result.user
    }
    settings.updateProfileExtras({
      username: editForm.value.username.trim() || undefined,
      bio: editForm.value.bio.trim()
    })
    editOpen.value = false
    ui.pushToast('资料已更新', 'success')
  } catch (error) {
    ui.pushToast(toErrorMessage(error, '资料更新失败'), 'error')
  } finally {
    editSaving.value = false
  }
}

function onPasswordChange(): void {
  ui.pushToast(COPY.securityPanel.passwordUnavailable, 'info')
}

function openDevices(): void {
  setSection('security')
}

function openAgent(): void {
  void router.push('/agent')
}

function resetPreferences(): void {
  settings.resetPreferences()
  ui.pushToast('已恢复默认偏好', 'success')
}

watch(
  section,
  (value) => {
    if (value === 'security') void loadDevices()
  },
  { immediate: true }
)

onMounted(() => {
  if (section.value === 'security' || section.value === 'overview') {
    void loadDevices()
  }
})
</script>

<template>
  <section class="personal-center" data-page="personal-center-v1">
    <header class="pc-header">
      <div>
        <h1>{{ COPY.title }}</h1>
        <p>{{ COPY.subtitle }}</p>
      </div>
      <div class="pc-header__actions">
        <AppButton variant="secondary" @click="openPublicProfile">
          <AppIcon name="external-link" :size="16" />
          {{ COPY.previewPublic }}
        </AppButton>
        <AppButton variant="primary" @click="openEdit">
          <AppIcon name="pencil" :size="16" />
          {{ COPY.editProfile }}
        </AppButton>
      </div>
    </header>

    <div class="pc-layout">
      <aside class="pc-profile-card" aria-label="个人身份">
        <input
          ref="avatarInput"
          class="pc-avatar-input"
          type="file"
          accept="image/jpeg,image/png,image/webp,.jpg,.jpeg,.png,.webp"
          :disabled="avatarUploading"
          @change="onAvatarSelected"
        />
        <button
          type="button"
          class="pc-avatar-btn"
          :disabled="avatarUploading"
          :aria-busy="avatarUploading"
          :aria-label="avatarUploading ? COPY.uploadingAvatar : COPY.changeAvatar"
          @click="triggerAvatarPick"
        >
          <AppAvatar
            class="pc-profile-card__avatar"
            :name="profile.displayName"
            :src="displayAvatarUrl"
            :size="128"
          />
          <span class="pc-avatar-btn__mask">
            {{ avatarUploading ? COPY.uploadingAvatar : COPY.changeAvatar }}
          </span>
        </button>
        <h2>{{ profile.displayName }}</h2>
        <p class="pc-username">@{{ profile.username }}</p>
        <p v-if="metaLine" class="pc-meta">{{ metaLine }}</p>
        <p v-if="profile.bio" class="pc-bio">{{ profile.bio }}</p>
        <div v-if="profile.tags.length" class="pc-tags">
          <span v-for="tag in profile.tags" :key="tag">{{ tag }}</span>
        </div>
        <div class="pc-completion">
          <div class="pc-completion__row">
            <span>{{ COPY.completion }}</span>
            <strong>{{ profile.completion }}%</strong>
          </div>
          <div class="pc-completion__bar" role="progressbar" :aria-valuenow="profile.completion" aria-valuemin="0" aria-valuemax="100">
            <i :style="{ width: `${profile.completion}%` }" />
          </div>
        </div>
        <button type="button" class="pc-link" @click="openPublicProfile">
          {{ COPY.viewPublic }}
          <AppIcon name="chevron-right" :size="14" />
        </button>
      </aside>

      <div class="pc-main">
        <div class="pc-tabs" role="tablist" aria-label="个人中心分区">
          <button
            v-for="tab in tabs"
            :key="tab.id"
            type="button"
            role="tab"
            class="pc-tab"
            :class="{ active: section === tab.id }"
            :aria-selected="section === tab.id"
            @click="setSection(tab.id)"
          >
            {{ tab.label }}
          </button>
        </div>

        <div v-if="section === 'overview'" class="pc-overview">
          <div class="pc-panels">
            <article class="pc-panel">
              <header class="pc-panel__head">
                <div>
                  <h3>{{ COPY.profilePanel.title }}</h3>
                  <p>{{ COPY.profilePanel.subtitle }}</p>
                </div>
                <button type="button" class="pc-text-action" @click="openEdit">
                  <AppIcon name="pencil" :size="14" />
                  {{ COPY.profilePanel.edit }}
                </button>
              </header>
              <div class="pc-identity-row">
                <AppAvatar :name="profile.displayName" :src="displayAvatarUrl" :size="40" />
                <dl class="pc-rows">
                  <div>
                    <dt>{{ COPY.profilePanel.name }}</dt>
                    <dd>{{ profile.displayName }}</dd>
                  </div>
                  <div>
                    <dt>{{ COPY.profilePanel.username }}</dt>
                    <dd>@{{ profile.username }}</dd>
                  </div>
                  <div>
                    <dt>{{ COPY.profilePanel.bio }}</dt>
                    <dd>{{ profile.bio || '—' }}</dd>
                  </div>
                </dl>
              </div>
              <div class="pc-avatar-actions">
                <AppButton
                  variant="secondary"
                  :loading="avatarUploading"
                  :disabled="avatarUploading"
                  @click="triggerAvatarPick"
                >
                  {{ avatarUploading ? COPY.uploadingAvatar : COPY.changeAvatar }}
                </AppButton>
              </div>
            </article>

            <article class="pc-panel">
              <header class="pc-panel__head">
                <div>
                  <h3>{{ COPY.securityPanel.title }}</h3>
                  <p>{{ COPY.securityPanel.subtitle }}</p>
                </div>
              </header>
              <ul class="pc-status-list">
                <li>
                  <span class="label">{{ COPY.securityPanel.password }}</span>
                  <span class="value">
                    <i class="dot success" aria-hidden="true" />
                    {{ COPY.securityPanel.passwordValue }}
                  </span>
                  <button type="button" class="pc-text-action" @click="onPasswordChange">
                    {{ COPY.securityPanel.passwordAction }}
                  </button>
                </li>
                <li>
                  <span class="label">{{ COPY.securityPanel.captcha }}</span>
                  <span class="value">
                    <i class="dot accent" aria-hidden="true" />
                    {{ COPY.securityPanel.captchaValue }}
                  </span>
                </li>
                <li>
                  <span class="label">{{ COPY.securityPanel.devices }}</span>
                  <span class="value">{{ devices.length || 0 }} 台设备</span>
                  <button type="button" class="pc-text-action" @click="openDevices">
                    {{ COPY.securityPanel.devicesAction }}
                  </button>
                </li>
              </ul>
              <p class="pc-footnote">{{ COPY.securityPanel.unavailableHint }}</p>
            </article>

            <article class="pc-panel pc-panel--agent">
              <header class="pc-panel__head">
                <div>
                  <h3>{{ COPY.agentPanel.title }}</h3>
                  <p>{{ COPY.agentPanel.subtitle }}</p>
                </div>
              </header>
              <div class="pc-agent-status">
                <span class="agent-badge" aria-hidden="true">
                  <AppIcon name="bot" :size="18" />
                </span>
                <span class="value">
                  <i class="dot success" aria-hidden="true" />
                  {{ COPY.agentPanel.ready }}
                </span>
                <AppButton size="sm" variant="secondary" @click="openAgent">
                  {{ COPY.agentPanel.open }}
                </AppButton>
              </div>
              <ul class="pc-capabilities">
                <li>
                  <AppIcon name="check" :size="14" />
                  {{ COPY.agentPanel.createActivity }}
                </li>
                <li>
                  <AppIcon name="check" :size="14" />
                  {{ COPY.agentPanel.schedule }}
                </li>
              </ul>
            </article>
          </div>

          <article class="pc-panel pc-prefs">
            <header class="pc-panel__head">
              <h3>{{ COPY.preferences.title }}</h3>
            </header>
            <div class="pc-prefs__grid">
              <div class="pc-pref-row">
                <div>
                  <strong>{{ COPY.preferences.desktopNotify }}</strong>
                  <p>{{ COPY.preferences.desktopNotifyHint }}</p>
                </div>
                <button
                  type="button"
                  class="pc-switch"
                  role="switch"
                  :aria-checked="settings.desktopNotifications"
                  :aria-label="COPY.preferences.desktopNotify"
                  @click="settings.update({ desktopNotifications: !settings.desktopNotifications })"
                >
                  <span />
                </button>
              </div>
              <div class="pc-pref-row pc-pref-row--send">
                <div>
                  <strong>{{ COPY.preferences.sendMessage }}</strong>
                </div>
                <div class="pc-segment" role="group" :aria-label="COPY.preferences.sendMessage">
                  <button
                    type="button"
                    :class="{ active: settings.sendKey === 'enter' }"
                    @click="settings.update({ sendKey: 'enter' })"
                  >
                    {{ COPY.preferences.enterSend }}
                  </button>
                  <button
                    type="button"
                    :class="{ active: settings.sendKey === 'ctrl-enter' }"
                    @click="settings.update({ sendKey: 'ctrl-enter' })"
                  >
                    {{ COPY.preferences.ctrlEnterSend }}
                  </button>
                </div>
                <button type="button" class="pc-text-action muted" @click="resetPreferences">
                  {{ COPY.preferences.reset }}
                </button>
              </div>
              <div class="pc-pref-row">
                <div>
                  <strong>界面缩放</strong>
                  <p>整体缩放桌面端界面，快捷键 Ctrl + = / - / 0</p>
                </div>
                <div class="pc-zoom" role="group" aria-label="界面缩放">
                  <button
                    type="button"
                    class="pc-zoom__step"
                    aria-label="缩小界面"
                    :disabled="uiZoom.factor <= UI_ZOOM_MIN"
                    @click="uiZoom.zoomOut()"
                  >
                    −
                  </button>
                  <span class="pc-zoom__value">{{ uiZoom.label }}</span>
                  <button
                    type="button"
                    class="pc-zoom__step"
                    aria-label="放大界面"
                    :disabled="uiZoom.factor >= UI_ZOOM_MAX"
                    @click="uiZoom.zoomIn()"
                  >
                    +
                  </button>
                  <button type="button" class="pc-text-action muted" @click="uiZoom.reset()">
                    恢复默认
                  </button>
                </div>
              </div>
            </div>
          </article>
        </div>

        <div v-else-if="section === 'profile'" class="pc-section-panel">
          <article class="pc-panel">
            <header class="pc-panel__head">
              <div>
                <h3>{{ COPY.profilePanel.title }}</h3>
                <p>{{ COPY.profilePanel.subtitle }}</p>
              </div>
              <AppButton size="sm" @click="openEdit">{{ COPY.editProfile }}</AppButton>
            </header>
            <dl class="pc-rows stacked">
              <div>
                <dt>{{ COPY.profilePanel.name }}</dt>
                <dd>{{ profile.displayName }}</dd>
              </div>
              <div>
                <dt>{{ COPY.profilePanel.username }}</dt>
                <dd>@{{ profile.username }}</dd>
              </div>
              <div>
                <dt>{{ COPY.profilePanel.bio }}</dt>
                <dd>{{ profile.bio || '—' }}</dd>
              </div>
              <div>
                <dt>兴趣标签</dt>
                <dd>
                  <div v-if="profile.tags.length" class="pc-tags inline">
                    <span v-for="tag in profile.tags" :key="tag">{{ tag }}</span>
                  </div>
                  <template v-else>—</template>
                </dd>
              </div>
            </dl>
          </article>
        </div>

        <div v-else-if="section === 'security'" class="pc-section-panel">
          <article class="pc-panel">
            <header class="pc-panel__head">
              <div>
                <h3>{{ COPY.securityPanel.title }}</h3>
                <p>{{ COPY.securityPanel.subtitle }}</p>
              </div>
              <AppButton size="sm" variant="secondary" @click="loadDevices">刷新设备</AppButton>
            </header>
            <ul class="pc-status-list">
              <li>
                <span class="label">{{ COPY.securityPanel.password }}</span>
                <span class="value">
                  <i class="dot success" aria-hidden="true" />
                  {{ COPY.securityPanel.passwordValue }}
                </span>
                <button type="button" class="pc-text-action" @click="onPasswordChange">
                  {{ COPY.securityPanel.passwordAction }}
                </button>
              </li>
              <li>
                <span class="label">{{ COPY.securityPanel.captcha }}</span>
                <span class="value">
                  <i class="dot accent" aria-hidden="true" />
                  {{ COPY.securityPanel.captchaValue }}
                </span>
              </li>
            </ul>
            <p class="pc-footnote">{{ COPY.securityPanel.unavailableHint }}</p>

            <h4 class="pc-subheading">{{ COPY.securityPanel.devices }}</h4>
            <p class="pc-hint">撤销其他设备后，该设备将无法继续访问；撤销当前设备会立即退出。</p>
            <p v-if="devicesLoading" class="pc-hint">加载中…</p>
            <p v-else-if="devicesError" class="pc-error">{{ devicesError }}</p>
            <ul v-else-if="devices.length" class="device-list">
              <li v-for="device in devices" :key="device.sessionId">
                <div>
                  <strong>{{ device.deviceName || device.deviceId || '未知设备' }}</strong>
                  <span v-if="device.current" class="badge">当前</span>
                  <p class="meta">最近活跃：{{ formatTime(device.lastSeenAt) }}</p>
                </div>
                <AppButton
                  size="sm"
                  variant="secondary"
                  :disabled="revokingId === device.sessionId"
                  @click="revoke(device)"
                >
                  {{ revokingId === device.sessionId ? '撤销中…' : '撤销' }}
                </AppButton>
              </li>
            </ul>
            <p v-else class="pc-hint">暂无设备会话</p>
          </article>
        </div>

        <div v-else class="pc-section-panel">
          <article class="pc-panel">
            <header class="pc-panel__head">
              <div>
                <h3>{{ COPY.tabs.notifications }}</h3>
                <p>控制桌面提醒与消息预览</p>
              </div>
            </header>
            <div class="pc-prefs__grid stacked">
              <div class="pc-pref-row">
                <div>
                  <strong>{{ COPY.preferences.desktopNotify }}</strong>
                  <p>{{ COPY.preferences.desktopNotifyHint }}</p>
                </div>
                <button
                  type="button"
                  class="pc-switch"
                  role="switch"
                  :aria-checked="settings.desktopNotifications"
                  @click="settings.update({ desktopNotifications: !settings.desktopNotifications })"
                >
                  <span />
                </button>
              </div>
              <div class="pc-pref-row">
                <div>
                  <strong>隐藏消息预览</strong>
                  <p>通知中不展示消息正文</p>
                </div>
                <button
                  type="button"
                  class="pc-switch"
                  role="switch"
                  :aria-checked="settings.hideMessagePreview"
                  @click="settings.update({ hideMessagePreview: !settings.hideMessagePreview })"
                >
                  <span />
                </button>
              </div>
              <div class="pc-pref-row">
                <div>
                  <strong>免打扰</strong>
                  <p>暂时静音桌面通知</p>
                </div>
                <button
                  type="button"
                  class="pc-switch"
                  role="switch"
                  :aria-checked="settings.doNotDisturb"
                  @click="settings.update({ doNotDisturb: !settings.doNotDisturb })"
                >
                  <span />
                </button>
              </div>
            </div>
          </article>
        </div>

      </div>
    </div>

    <footer class="pc-footer">
      <span>{{ COPY.footer }}</span>
      <button type="button" class="pc-logout" @click="logout">
        <AppIcon name="logout" :size="16" />
        {{ COPY.logout }}
      </button>
    </footer>

    <AppDialog :open="editOpen" :title="COPY.editProfile" @close="editOpen = false">
      <form class="pc-edit-form" @submit.prevent="saveEdit">
        <label>
          <span>{{ COPY.profilePanel.name }}</span>
          <input v-model="editForm.displayName" type="text" maxlength="32" required />
        </label>
        <label>
          <span>{{ COPY.profilePanel.username }}</span>
          <input v-model="editForm.username" type="text" maxlength="32" />
        </label>
        <label>
          <span>{{ COPY.profilePanel.bio }}</span>
          <textarea v-model="editForm.bio" rows="3" maxlength="120" />
        </label>
      </form>
      <template #footer>
        <div class="pc-edit-actions">
          <AppButton variant="secondary" :disabled="editSaving" @click="editOpen = false">
            取消
          </AppButton>
          <AppButton variant="primary" :loading="editSaving" @click="saveEdit">
            保存
          </AppButton>
        </div>
      </template>
    </AppDialog>
  </section>
</template>

<style scoped>
.personal-center {
  box-sizing: border-box;
  min-height: 0;
  height: auto;
  max-height: 100%;
  overflow: auto;
  padding: 28px 36px 28px;
  display: flex;
  flex-direction: column;
  background:
    radial-gradient(1200px 480px at 100% 0%, #eaf2ff 0%, transparent 55%),
    radial-gradient(900px 420px at 0% 100%, #f3f7fd 0%, transparent 50%),
    var(--ds-color-bg, #f5f7fb);
  color: var(--ds-color-ink, #202a38);
}

.pc-header {
  display: flex;
  flex-shrink: 0;
  justify-content: space-between;
  gap: 16px;
  align-items: flex-start;
  margin-bottom: 20px;
}

.pc-header h1 {
  margin: 0;
  font-size: 28px;
  font-weight: 700;
  letter-spacing: -0.02em;
}

.pc-header p {
  margin: 6px 0 0;
  color: var(--ds-color-muted);
  font-size: 14px;
}

.pc-header__actions {
  display: flex;
  gap: 10px;
  flex-shrink: 0;
}

.pc-layout {
  display: grid;
  flex: 1 0 auto;
  grid-template-columns: minmax(250px, 0.85fr) minmax(0, 2.75fr);
  gap: 18px;
  align-items: stretch;
}

.pc-profile-card,
.pc-panel {
  background: #fff;
  border: 1px solid var(--ds-color-border);
  border-radius: 12px;
  box-shadow: 0 8px 24px rgba(15, 23, 42, 0.04);
}

.pc-avatar-input {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border: 0;
}

.pc-avatar-btn {
  position: relative;
  display: inline-grid;
  place-items: center;
  padding: 0;
  border: 0;
  background: transparent;
  border-radius: 14px;
  cursor: pointer;
  color: inherit;
}

.pc-avatar-btn:disabled {
  cursor: progress;
}

.pc-avatar-btn__mask {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  border-radius: 10px;
  background: rgba(15, 23, 42, 0.55);
  color: #fff;
  font-size: 13px;
  font-weight: 600;
  opacity: 0;
  transition: opacity 0.15s ease;
  pointer-events: none;
  padding: 8px;
  text-align: center;
  line-height: 1.3;
}

.pc-avatar-btn:hover .pc-avatar-btn__mask,
.pc-avatar-btn:focus-visible .pc-avatar-btn__mask,
.pc-avatar-btn[aria-busy='true'] .pc-avatar-btn__mask {
  opacity: 1;
}

.pc-avatar-actions {
  margin-top: 14px;
}

.pc-profile-card {
  position: relative;
  padding: 32px 24px 20px;
  text-align: center;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  box-sizing: border-box;
  min-height: 0;
}

.pc-profile-card h2 {
  margin: 10px 0 0;
  font-size: 22px;
}

.pc-username {
  margin: 0;
  color: var(--ds-color-muted);
  font-size: 13px;
}

.pc-meta,
.pc-bio,
.pc-hint,
.pc-footnote {
  margin: 0;
  color: var(--ds-color-muted);
  font-size: 13px;
  line-height: 1.5;
}

.pc-bio {
  margin-top: 6px;
  max-width: 28ch;
}

.pc-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  justify-content: center;
  margin-top: 8px;
}

.pc-tags.inline {
  justify-content: flex-start;
}

.pc-tags span {
  padding: 4px 10px;
  border-radius: 999px;
  background: #f1f4f8;
  color: #5b6573;
  font-size: 12px;
}

.pc-completion {
  width: 100%;
  margin-top: 14px;
  text-align: left;
}

.pc-completion__row {
  display: flex;
  justify-content: space-between;
  font-size: 12px;
  color: var(--ds-color-muted);
  margin-bottom: 6px;
}

.pc-completion__row strong {
  color: var(--ds-color-accent-strong);
  font-weight: 600;
}

.pc-completion__bar {
  height: 6px;
  border-radius: 999px;
  background: #e8eef7;
  overflow: hidden;
}

.pc-completion__bar i {
  display: block;
  height: 100%;
  background: var(--ds-color-accent);
  border-radius: inherit;
}

.pc-link {
  margin-top: auto;
  padding-top: 18px;
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  font-size: 13px;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.pc-main {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.pc-tabs {
  display: flex;
  flex-shrink: 0;
  gap: 22px;
  border-bottom: 1px solid var(--ds-color-border);
}

.pc-tab {
  border: 0;
  background: transparent;
  padding: 10px 2px 12px;
  color: #5b6573;
  font-size: 14px;
  cursor: pointer;
  position: relative;
}

.pc-tab.active {
  color: var(--ds-color-accent-strong);
  font-weight: 600;
}

.pc-tab.active::after {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  bottom: -1px;
  height: 2px;
  background: var(--ds-color-accent);
  border-radius: 2px;
}

.pc-overview,
.pc-section-panel {
  display: flex;
  flex-direction: column;
  gap: 14px;
  flex: 1 1 auto;
}

.pc-overview {
  display: grid;
  grid-template-rows: minmax(min-content, 1fr) auto;
}

.pc-panels {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 14px;
  align-items: stretch;
}

.pc-panel {
  padding: 16px 16px 14px;
  display: grid;
  gap: 12px;
  align-content: start;
  box-sizing: border-box;
  min-height: 0;
}

.pc-panels > .pc-panel {
  grid-template-rows: auto 1fr auto;
}

.pc-section-panel > .pc-panel {
  flex: 1 0 auto;
}

.pc-panel__head {
  display: flex;
  justify-content: space-between;
  gap: 10px;
  align-items: flex-start;
}

.pc-panel__head h3,
.pc-subheading {
  margin: 0;
  font-size: 15px;
}

.pc-panel__head p {
  margin: 4px 0 0;
  color: var(--ds-color-muted);
  font-size: 12px;
  line-height: 1.4;
}

.pc-text-action {
  border: 0;
  background: transparent;
  color: var(--ds-color-accent-strong);
  cursor: pointer;
  font-size: 13px;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0;
  white-space: nowrap;
}

.pc-text-action.muted {
  color: var(--ds-color-muted);
}

.pc-identity-row {
  display: flex;
  flex-direction: column;
  gap: 12px;
  align-items: flex-start;
}

.pc-rows {
  margin: 0;
  width: 100%;
  display: grid;
  gap: 0;
}

.pc-rows > div {
  display: grid;
  grid-template-columns: 64px 1fr;
  gap: 8px;
  align-items: start;
  padding: 12px 0;
  border-bottom: 1px solid var(--ds-color-border);
}

.pc-rows > div:last-child {
  border-bottom: 0;
}

.pc-identity-row .pc-rows > div:last-child {
  grid-template-columns: 1fr;
  align-content: start;
}

.pc-identity-row .pc-rows {
  flex: 1;
}

.pc-identity-row .pc-rows > div {
  padding: 10px 0;
}

.pc-identity-row .pc-rows > div:not(:last-child) {
  align-items: center;
}

.pc-rows.stacked > div {
  grid-template-columns: 88px 1fr;
  padding: 10px 0;
  border-bottom: 1px solid var(--ds-color-border);
}

.pc-rows.stacked > div:last-child {
  border-bottom: 0;
}

.pc-rows dt {
  margin: 0;
  color: var(--ds-color-muted);
  font-size: 12px;
}

.pc-rows dd {
  margin: 0;
  font-size: 13px;
  line-height: 1.45;
  word-break: break-word;
}

.pc-status-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 0;
}

.pc-status-list li {
  display: grid;
  grid-template-columns: 1fr auto auto;
  gap: 10px;
  align-items: center;
  font-size: 13px;
  padding: 14px 0;
  border-bottom: 1px solid var(--ds-color-border);
}

.pc-status-list .label {
  color: var(--ds-color-muted);
}

.pc-status-list .value,
.pc-agent-status .value {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  display: inline-block;
}

.dot.success {
  background: #2fa66a;
}

.dot.accent {
  background: var(--ds-color-accent);
}

.pc-footnote {
  margin-top: 2px;
}

.pc-agent-status {
  display: flex;
  align-items: center;
  gap: 10px;
}

.agent-badge {
  width: 36px;
  height: 36px;
  border-radius: 10px;
  border: 1px solid #cfe0fb;
  color: var(--ds-color-accent-strong);
  display: grid;
  place-items: center;
  background: #f3f8ff;
}

.pc-capabilities {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 0;
  color: var(--ds-color-muted);
  font-size: 13px;
}

.pc-capabilities li {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--ds-color-ink);
  padding: 14px 0;
  border-top: 1px solid var(--ds-color-border);
}

.pc-capabilities :deep(.app-icon) {
  color: var(--ds-color-accent);
}

.pc-prefs__grid {
  display: grid;
  grid-template-columns: 1fr;
  gap: 0;
  align-items: center;
}

.pc-prefs {
  gap: 0;
}

.pc-prefs .pc-panel__head {
  padding-bottom: 12px;
}

.pc-prefs .pc-pref-row {
  min-height: 52px;
  padding: 12px 0;
  border-top: 1px solid var(--ds-color-border);
}

.pc-prefs .pc-pref-row > div:first-child {
  display: flex;
  align-items: baseline;
  gap: 24px;
}

.pc-prefs .pc-pref-row p {
  margin: 0;
}

.pc-pref-row--send {
  display: grid;
  grid-template-columns: minmax(100px, 1fr) auto minmax(100px, 1fr);
}

.pc-zoom {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.pc-zoom__step {
  width: 26px;
  height: 26px;
  border-radius: 7px;
  border: 1px solid var(--ds-color-border);
  background: #fff;
  color: var(--ds-color-ink);
  font-size: 15px;
  line-height: 1;
  cursor: pointer;
  display: grid;
  place-items: center;
}

.pc-zoom__step:hover:not(:disabled) {
  background: #f2f6fd;
  border-color: #cfe0fb;
}

.pc-zoom__step:disabled {
  opacity: 0.45;
  cursor: default;
}

.pc-zoom__value {
  min-width: 46px;
  text-align: center;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  color: var(--ds-color-ink);
}

.pc-pref-row--send > .pc-text-action {
  justify-self: end;
}

.pc-prefs__grid.stacked {
  grid-template-columns: 1fr;
}

.pc-pref-row {
  display: flex;
  justify-content: space-between;
  gap: 16px;
  align-items: center;
}

.pc-pref-row strong {
  font-size: 14px;
}

.pc-pref-row p {
  margin: 4px 0 0;
  color: var(--ds-color-muted);
  font-size: 12px;
}

.pc-switch {
  width: 44px;
  height: 24px;
  border-radius: 999px;
  border: 0;
  background: #d5dbe6;
  position: relative;
  cursor: pointer;
  flex-shrink: 0;
  transition: background 120ms ease;
}

.pc-switch span {
  position: absolute;
  top: 3px;
  left: 3px;
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: #fff;
  transition: transform 120ms ease;
  box-shadow: 0 1px 3px rgba(15, 23, 42, 0.2);
}

.pc-switch[aria-checked='true'] {
  background: var(--ds-color-accent);
}

.pc-switch[aria-checked='true'] span {
  transform: translateX(20px);
}

.pc-segment {
  display: inline-flex;
  border: 1px solid var(--ds-color-border);
  border-radius: 8px;
  overflow: hidden;
  background: #f7f9fc;
}

.pc-segment button {
  border: 0;
  background: transparent;
  padding: 7px 12px;
  font-size: 12px;
  color: var(--ds-color-muted);
  cursor: pointer;
}

.pc-segment button.active {
  background: #fff;
  color: var(--ds-color-accent-strong);
  font-weight: 600;
  box-shadow: inset 0 0 0 1px #cfe0fb;
}

.pc-subheading {
  margin-top: 8px;
}

.device-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 10px;
}

.device-list li {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  align-items: center;
  border-bottom: 1px solid var(--ds-color-border);
  padding-bottom: 10px;
}

.badge {
  margin-left: 8px;
  font-size: 11px;
  color: var(--ds-color-accent);
}

.meta {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--ds-color-muted);
}

.pc-error {
  margin: 0;
  color: var(--ds-color-danger);
  font-size: 13px;
}

.pc-footer {
  display: flex;
  flex-shrink: 0;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  margin-top: 0;
  padding-top: 16px;
  color: var(--ds-color-muted);
  font-size: 12px;
}

.pc-logout {
  border: 1px solid #f0d3d0;
  background: #fff;
  color: var(--ds-color-danger);
  border-radius: 8px;
  padding: 8px 12px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
  font-size: 13px;
}

.pc-logout:hover {
  background: #fff7f6;
}

.pc-edit-form {
  display: grid;
  gap: 12px;
}

.pc-edit-form label {
  display: grid;
  gap: 6px;
  font-size: 13px;
  color: var(--ds-color-muted);
}

.pc-edit-form input,
.pc-edit-form textarea {
  border: 1px solid var(--ds-color-border);
  border-radius: 8px;
  padding: 10px 12px;
  font: inherit;
  color: var(--ds-color-ink);
  resize: vertical;
}

.pc-edit-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  width: 100%;
}

@media (max-width: 1280px) {
  .pc-panels {
    grid-template-columns: 1fr;
  }

  .pc-prefs__grid {
    grid-template-columns: 1fr;
  }

  .pc-pref-row--send {
    grid-template-columns: 1fr auto;
  }

  .pc-pref-row--send > .pc-text-action {
    grid-column: 2;
  }

  .pc-prefs .pc-pref-row > div:first-child {
    flex-wrap: wrap;
    gap: 4px 16px;
  }
}

@media (max-width: 960px) {
  .personal-center {
    padding: 20px 16px;
  }

  .pc-header {
    display: grid;
  }

  .pc-layout {
    flex-grow: 0;
    grid-template-columns: 1fr;
    align-items: start;
  }

  .pc-profile-card {
    height: auto;
  }

  .pc-panels .pc-panel {
    height: auto;
  }

  .pc-header__actions {
    justify-content: flex-start;
    flex-wrap: wrap;
  }

  .pc-footer {
    margin-top: auto;
  }
}
</style>
