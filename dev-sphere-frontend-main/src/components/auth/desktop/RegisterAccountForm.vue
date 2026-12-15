<script setup lang="ts">
import { computed, ref } from 'vue'
import { registerDesktopAccount } from '../../../services/desktopAuthService'
import { formatAuthError } from '../../../utils/authError'

const props = defineProps<{
  initialUsername?: string
}>()

const emit = defineEmits<{
  success: [username: string]
  back: []
}>()

const username = ref(props.initialUsername?.trim() ?? '')
const password = ref('')
const confirmPassword = ref('')
const showPassword = ref(false)
const showConfirm = ref(false)
const busy = ref(false)
const error = ref('')
const fieldError = ref('')
let requestSeq = 0

const canSubmit = computed(
  () =>
    Boolean(username.value.trim()) &&
    Boolean(password.value) &&
    Boolean(confirmPassword.value) &&
    !busy.value
)

function validate(): boolean {
  fieldError.value = ''
  if (!username.value.trim()) {
    fieldError.value = '请输入用户名'
    return false
  }
  if (password.value.length < 6) {
    fieldError.value = '密码至少 6 位'
    return false
  }
  if (password.value !== confirmPassword.value) {
    fieldError.value = '两次输入的密码不一致'
    return false
  }
  return true
}

async function onSubmit(): Promise<void> {
  error.value = ''
  if (!validate()) return
  const seq = ++requestSeq
  busy.value = true
  try {
    const result = await registerDesktopAccount({
      username: username.value.trim(),
      password: password.value
    })
    if (seq !== requestSeq) return
    password.value = ''
    confirmPassword.value = ''
    emit('success', result.username)
  } catch (err) {
    if (seq !== requestSeq) return
    error.value = formatAuthError(err, '注册失败，请稍后重试')
  } finally {
    if (seq === requestSeq) busy.value = false
  }
}

function onBack(): void {
  requestSeq += 1
  password.value = ''
  confirmPassword.value = ''
  emit('back')
}
</script>

<template>
  <form class="register-account-form" @submit.prevent="onSubmit">
    <p v-if="error" class="auth-error" role="alert" aria-live="assertive">{{ error }}</p>
    <p v-else-if="fieldError" class="auth-error" role="alert" aria-live="assertive">{{ fieldError }}</p>

    <div class="auth-field">
      <label class="auth-label" for="desktop-register-username">用户名</label>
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
          id="desktop-register-username"
          v-model="username"
          name="username"
          autocomplete="username"
          placeholder="请输入用户名"
          :disabled="busy"
        />
      </div>
    </div>

    <div class="auth-field">
      <label class="auth-label" for="desktop-register-password">密码</label>
      <div class="auth-input-wrap">
        <span class="auth-leading" aria-hidden="true">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
            <rect x="5" y="10" width="14" height="10" rx="2" stroke="currentColor" stroke-width="1.6" />
            <path d="M8 10V8a4 4 0 0 1 8 0v2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
          </svg>
        </span>
        <input
          id="desktop-register-password"
          v-model="password"
          name="password"
          :type="showPassword ? 'text' : 'password'"
          autocomplete="new-password"
          placeholder="请输入密码"
          :disabled="busy"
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
              d="M9.9 5.1A10.5 10.5 0 0 1 12 5c6.5 0 10 7 10 7a16.4 16.4 0 0 1-3.2 3.8"
              stroke="currentColor"
              stroke-width="1.6"
              stroke-linecap="round"
            />
          </svg>
        </button>
      </div>
    </div>

    <div class="auth-field">
      <label class="auth-label" for="desktop-register-confirm">确认密码</label>
      <div class="auth-input-wrap">
        <span class="auth-leading" aria-hidden="true">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
            <rect x="5" y="10" width="14" height="10" rx="2" stroke="currentColor" stroke-width="1.6" />
            <path d="M8 10V8a4 4 0 0 1 8 0v2" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
          </svg>
        </span>
        <input
          id="desktop-register-confirm"
          v-model="confirmPassword"
          name="confirmPassword"
          :type="showConfirm ? 'text' : 'password'"
          autocomplete="new-password"
          placeholder="请再次输入密码"
          :disabled="busy"
        />
        <button
          type="button"
          class="auth-trailing"
          :aria-label="showConfirm ? '隐藏密码' : '显示密码'"
          :disabled="busy"
          @click="showConfirm = !showConfirm"
        >
          <svg v-if="!showConfirm" width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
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
              d="M9.9 5.1A10.5 10.5 0 0 1 12 5c6.5 0 10 7 10 7a16.4 16.4 0 0 1-3.2 3.8"
              stroke="currentColor"
              stroke-width="1.6"
              stroke-linecap="round"
            />
          </svg>
        </button>
      </div>
    </div>

    <button type="submit" class="auth-submit" :disabled="!canSubmit">
      <span v-if="busy" class="spinner" aria-hidden="true" />
      <span>{{ busy ? '创建中…' : '创建账号' }}</span>
    </button>

    <p class="auth-secondary">
      已有账号？
      <button type="button" :disabled="busy" @click="onBack">返回登录</button>
    </p>
  </form>
</template>
