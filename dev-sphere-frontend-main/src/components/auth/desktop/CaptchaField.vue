<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from 'vue'
import { getPlatform } from '../../../platform'
import { formatAuthError } from '../../../utils/authError'

const props = defineProps<{
  modelValue: string
  disabled?: boolean
  /** When true, parent owns login error — refresh failure must not clear it. */
  preserveExternalError?: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [value: string]
  'challenge-change': [payload: { uuid: string; ready: boolean }]
  'refresh-error': [message: string]
}>()

const platform = getPlatform()
const imageDataUrl = ref('')
const uuid = ref('')
const loading = ref(false)
const loadError = ref('')
let requestSeq = 0
let disposed = false

const inputId = 'desktop-auth-captcha'

async function refresh(): Promise<void> {
  if (props.disabled || loading.value) return
  if (!platform.session.captcha) {
    loadError.value = '当前环境无法获取图形验证码'
    emit('challenge-change', { uuid: '', ready: false })
    return
  }

  const seq = ++requestSeq
  loading.value = true
  loadError.value = ''
  emit('update:modelValue', '')

  try {
    const challenge = await platform.session.captcha()
    if (disposed || seq !== requestSeq) return
    uuid.value = challenge.uuid
    imageDataUrl.value = challenge.imageDataUrl
    emit('challenge-change', { uuid: challenge.uuid, ready: true })
  } catch (err) {
    if (disposed || seq !== requestSeq) return
    uuid.value = ''
    imageDataUrl.value = ''
    const message = formatAuthError(err, '验证码加载失败，点击重试')
    loadError.value = '验证码加载失败，点击重试'
    emit('challenge-change', { uuid: '', ready: false })
    if (!props.preserveExternalError) {
      emit('refresh-error', message)
    } else {
      emit('refresh-error', '')
    }
  } finally {
    if (seq === requestSeq) loading.value = false
  }
}

function onInput(event: Event): void {
  emit('update:modelValue', (event.target as HTMLInputElement).value)
}

watch(
  () => props.disabled,
  (locked) => {
    if (locked) requestSeq += 1
  }
)

onMounted(() => {
  void refresh()
})

onUnmounted(() => {
  disposed = true
  requestSeq += 1
})

defineExpose({ refresh, uuid, ready: () => Boolean(uuid.value && imageDataUrl.value) })
</script>

<template>
  <div class="auth-field">
    <label class="auth-label" :for="inputId">图形验证码</label>
    <div class="captcha-controls">
      <div class="auth-input-wrap" :class="{ 'is-invalid': Boolean(loadError) && !imageDataUrl }">
        <span class="auth-leading" aria-hidden="true">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none">
            <rect x="3" y="5" width="18" height="14" rx="2" stroke="currentColor" stroke-width="1.6" />
            <path d="M7 15l3-3 2 2 4-4 1 1" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
          </svg>
        </span>
        <input
          :id="inputId"
          :value="modelValue"
          name="captcha"
          autocomplete="off"
          maxlength="8"
          placeholder="请输入图中字符"
          :disabled="disabled || loading || !imageDataUrl"
          @input="onInput"
        />
      </div>
      <div class="captcha-image-block">
        <div class="captcha-image-row">
          <button
            type="button"
            class="captcha-image-btn"
            :disabled="disabled || loading"
            :aria-label="loadError ? '验证码加载失败，点击重试' : '点击图片刷新验证码'"
            @click="refresh"
          >
            <img v-if="imageDataUrl" :src="imageDataUrl" alt="图形验证码" />
            <span v-else class="captcha-fallback">
              {{ loading ? '加载中…' : loadError || '点击获取' }}
            </span>
          </button>
          <button
            type="button"
            class="captcha-refresh"
            :disabled="disabled || loading"
            aria-label="刷新验证码"
            title="刷新验证码"
            @click="refresh"
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
              <path
                d="M20 12a8 8 0 1 1-2.3-5.6"
                stroke="currentColor"
                stroke-width="1.8"
                stroke-linecap="round"
              />
              <path d="M20 5v5h-5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
          </button>
        </div>
        <p class="captcha-hint">点击图片刷新</p>
      </div>
    </div>
  </div>
</template>
