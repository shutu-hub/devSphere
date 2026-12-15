<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import AuthCard from '../../components/auth/desktop/AuthCard.vue'
import AuthFooter from '../../components/auth/desktop/AuthFooter.vue'
import LoginBackdrop from '../../components/auth/desktop/LoginBackdrop.vue'
import PasswordLoginForm from '../../components/auth/desktop/PasswordLoginForm.vue'
import RegisterAccountForm from '../../components/auth/desktop/RegisterAccountForm.vue'
import TitleBar from '../../components/shell/TitleBar.vue'
import { getPlatform } from '../../platform'
import { resolveSafeRedirect } from '../../router/desktop'
import { useSessionStore } from '../../stores/sessionStore'
import { useUiStore } from '../../stores/uiStore'
import { formatAuthError } from '../../utils/authError'
import '../../styles/login.css'

type AuthMode = 'login' | 'register'

const route = useRoute()
const router = useRouter()
const session = useSessionStore()
const ui = useUiStore()
const platform = getPlatform()

const mode = ref<AuthMode>('login')
const account = ref('')
const password = ref('')
const captcha = ref('')
const captchaUuid = ref('')
const captchaReady = ref(false)
const localError = ref('')
const successMessage = ref('')
const submitting = ref(false)
const loginFormRef = ref<InstanceType<typeof PasswordLoginForm> | null>(null)
let submitSeq = 0
let disposed = false

const isDevDemo = computed(() => import.meta.env.DEV && platform.kind === 'fixture')
/** Desktop device-session login ignores captcha; Fixture keeps the field for demo UX. */
const requireCaptcha = computed(() => platform.kind !== 'electron')
const cardTitle = computed(() => (mode.value === 'login' ? '登录 DevSphere' : '创建账号'))
const cardSubtitle = computed(() =>
  mode.value === 'login' ? '欢迎回来，继续你的连接与灵感' : '填写用户名与密码，创建后请返回登录'
)

function onChallengeChange(payload: { uuid: string; ready: boolean }): void {
  captchaUuid.value = payload.uuid
  captchaReady.value = payload.ready
}

onMounted(() => {
  if (route.query.reason === 'session_expired') {
    localError.value = '登录已失效，请重新登录'
  }
})

function onRefreshError(message: string): void {
  if (!message) return
  if (!localError.value) localError.value = message
}

function openRegister(): void {
  submitSeq += 1
  mode.value = 'register'
  localError.value = ''
  password.value = ''
  captcha.value = ''
  captchaUuid.value = ''
  captchaReady.value = false
}

function backToLogin(): void {
  submitSeq += 1
  mode.value = 'login'
  localError.value = ''
  password.value = ''
  captcha.value = ''
}

function onRegisterSuccess(username: string): void {
  account.value = username
  password.value = ''
  captcha.value = ''
  successMessage.value = '账号创建成功，请登录'
  mode.value = 'login'
  localError.value = ''
}

async function onLoginSubmit(): Promise<void> {
  if (submitting.value || session.busy) return
  localError.value = ''
  successMessage.value = ''
  const username = account.value.trim()
  if (!username) {
    localError.value = '请输入用户名'
    return
  }
  if (!password.value) {
    localError.value = '请输入密码'
    return
  }
  // Electron desktop sessions do not require captcha; Fixture still validates the demo field.
  const requireCaptcha = platform.kind !== 'electron'
  if (requireCaptcha && (!captchaReady.value || !captchaUuid.value || !captcha.value.trim())) {
    localError.value = '请输入图形验证码'
    return
  }

  const seq = ++submitSeq
  submitting.value = true
  try {
    await session.login({
      account: username,
      password: password.value,
      uuid: requireCaptcha ? captchaUuid.value : undefined,
      captcha: requireCaptcha ? captcha.value.trim() : undefined
    })
    if (disposed || seq !== submitSeq) return
    if (session.snapshot.status !== 'authenticated' || !session.snapshot.user) {
      localError.value = '无法完成登录，请稍后重试'
      password.value = ''
      captcha.value = ''
      if (requireCaptcha) await loginFormRef.value?.refreshCaptchaAfterFailure()
      return
    }
    if (session.snapshot.ephemeralOnly && platform.kind === 'electron') {
      ui.pushToast('凭证无法安全保存，本次退出后需重新登录', 'info')
    }
    password.value = ''
    captcha.value = ''
    const target = resolveSafeRedirect(route.query.redirect, router)
    await router.replace(target)
  } catch (err) {
    if (disposed || seq !== submitSeq) return
    const loginMessage = formatAuthError(err, '登录失败，请稍后重试')
    localError.value = loginMessage
    password.value = ''
    captcha.value = ''
    if (requireCaptcha) {
      try {
        await loginFormRef.value?.refreshCaptchaAfterFailure()
      } catch {
        // refresh failure must not overwrite the original login error
      }
    }
    localError.value = loginMessage
  } finally {
    if (seq === submitSeq) submitting.value = false
  }
}

onUnmounted(() => {
  disposed = true
  submitSeq += 1
})
</script>

<template>
  <div class="desktop-auth">
    <TitleBar brand="DevSphere" title="" variant="auth" />
    <LoginBackdrop />
    <main class="auth-main">
      <AuthCard :title="cardTitle" :subtitle="cardSubtitle" :show-tabs="mode === 'login'">
        <PasswordLoginForm
          v-if="mode === 'login'"
          ref="loginFormRef"
          v-model:account="account"
          v-model:password="password"
          v-model:captcha="captcha"
          :busy="submitting || session.busy"
          :error="localError"
          :success-message="successMessage"
          :require-captcha="requireCaptcha"
          @challenge-change="onChallengeChange"
          @refresh-error="onRefreshError"
          @submit="onLoginSubmit"
          @create-account="openRegister"
        />
        <RegisterAccountForm
          v-else
          :initial-username="account"
          @success="onRegisterSuccess"
          @back="backToLogin"
        />
        <template v-if="isDevDemo" #after-legal>
          <p class="auth-demo-badge">Fixture 演示模式 · 验证码为固定样例</p>
        </template>
      </AuthCard>
    </main>
    <AuthFooter />
  </div>
</template>
