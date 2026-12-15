<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import CaptchaField from './CaptchaField.vue'

const props = withDefaults(
  defineProps<{
    account: string
    password: string
    captcha: string
    busy?: boolean
    error?: string
    captchaLocked?: boolean
    successMessage?: string
    /** Desktop device-session login does not require captcha; Fixture keeps it for demo UX. */
    requireCaptcha?: boolean
  }>(),
  { requireCaptcha: true }
)

const emit = defineEmits<{
  'update:account': [value: string]
  'update:password': [value: string]
  'update:captcha': [value: string]
  'challenge-change': [payload: { uuid: string; ready: boolean }]
  submit: []
  createAccount: []
  'refresh-error': [message: string]
}>()

const showPassword = ref(false)
const captchaRef = ref<InstanceType<typeof CaptchaField> | null>(null)
const captchaReady = ref(false)

const canSubmit = computed(() => {
  if (!props.account.trim() || !props.password || props.busy) return false
  if (!props.requireCaptcha) return true
  return captchaReady.value && Boolean(props.captcha.trim())
})

function onChallengeChange(payload: { uuid: string; ready: boolean }): void {
  captchaReady.value = payload.ready
  emit('challenge-change', payload)
}

function onSubmit(): void {
  if (!canSubmit.value) return
  emit('submit')
}

async function refreshCaptchaAfterFailure(): Promise<void> {
  await captchaRef.value?.refresh()
}

watch(
  () => props.captchaLocked,
  (locked) => {
    if (locked) captchaReady.value = false
  }
)

defineExpose({ refreshCaptchaAfterFailure })
</script>

<template>
  <form class="password-login-form" @submit.prevent="onSubmit">
    <p v-if="successMessage" class="auth-success" role="status">{{ successMessage }}</p>
    <p v-if="error" class="auth-error" role="alert" aria-live="assertive">{{ error }}</p>

    <div class="auth-field">
      <label class="auth-label" for="desktop-auth-username">用户名</label>
      <div class="auth-input-wrap">
        <span class="auth-leading" aria-hidden="true">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
            <circle cx="12" cy="8" r="3.5" stroke="currentColor" stroke-width="1.6" />
            <path
              d="M5 19c1.5-3.2 4-4.8 7-4.8s5.5 1.6 7 4.8"
              stroke="currentColor"
              stroke-width="1.6"
              stroke-linecap="round"
            />
          </svg>
        </span>
        <input
          id="desktop-auth-username"
          :value="account"
          name="username"
          autocomplete="username"
          placeholder="请输入用户名"
          :disabled="busy"
          @input="emit('update:account', ($event.target as HTMLInputElement).value)"
        />
      </div>
    </div>

    <div class="auth-field">
      <label class="auth-label" for="desktop-auth-password">密码</label>
      <div class="auth-input-wrap">
        <span class="auth-leading" aria-hidden="true">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
            <rect x="5" y="10" width="14" height="10" rx="2" stroke="currentColor" stroke-width="1.6" />
            <path d="M8 10V8a4 4 0 0 1 8 0v2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
          </svg>
        </span>
        <input
          id="desktop-auth-password"
          :value="password"
          name="password"
          :type="showPassword ? 'text' : 'password'"
          autocomplete="current-password"
          placeholder="请输入密码"
          :disabled="busy"
          @input="emit('update:password', ($event.target as HTMLInputElement).value)"
        />
        <button
          type="button"
          class="auth-trailing"
          :aria-label="showPassword ? '隐藏密码' : '显示密码'"
          :disabled="busy"
          @click="showPassword = !showPassword"
        >
          <svg v-if="!showPassword" width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path
              d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6S2 12 2 12z"
              stroke="currentColor"
              stroke-width="1.6"
            />
            <circle cx="12" cy="12" r="2.5" stroke="currentColor" stroke-width="1.6" />
          </svg>
          <svg v-else width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path d="M3 3l18 18" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
            <path
              d="M9.9 5.1A10.5 10.5 0 0 1 12 5c6.5 0 10 7 10 7a16.4 16.4 0 0 1-3.2 3.8M6.1 6.1C3.8 7.8 2 12 2 12s3.5 6 10 6c1.4 0 2.7-.3 3.8-.7"
              stroke="currentColor"
              stroke-width="1.6"
              stroke-linecap="round"
            />
          </svg>
        </button>
      </div>
    </div>

    <CaptchaField
      ref="captchaRef"
      :model-value="captcha"
      :disabled="busy || captchaLocked"
      :preserve-external-error="Boolean(error)"
      @update:model-value="emit('update:captcha', $event)"
      @challenge-change="onChallengeChange"
      @refresh-error="emit('refresh-error', $event)"
    />

    <div class="auth-options">
      <label class="auth-remember">
        <input type="checkbox" disabled tabindex="-1" />
        记住我
      </label>
      <button type="button" class="auth-forgot" disabled title="密码找回暂未开放">忘记密码？</button>
    </div>
    <p class="auth-unavailable-note">验证码登录、记住我与密码找回暂未开放</p>

    <button type="submit" class="auth-submit" :disabled="!canSubmit">
      <span v-if="busy" class="spinner" aria-hidden="true" />
      <span>{{ busy ? '登录中…' : '登录' }}</span>
      <svg v-if="!busy" width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <path d="M5 12h12M13 6l6 6-6 6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>

    <p class="auth-secondary">
      还没有账号？
      <button type="button" :disabled="busy" @click="emit('createAccount')">创建账号</button>
    </p>
  </form>
</template>
