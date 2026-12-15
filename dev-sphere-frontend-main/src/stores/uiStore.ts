import { defineStore } from 'pinia'
import { ref } from 'vue'
import type { ConnectionStatus } from '../../shared/contracts'

export interface ToastItem {
  id: string
  message: string
  tone: 'info' | 'success' | 'error'
}

export const useUiStore = defineStore('desktop-ui', () => {
  const connectionStatus = ref<ConnectionStatus>('unsupported')
  const toasts = ref<ToastItem[]>([])
  const dialogOpen = ref(false)

  function setConnectionStatus(status: ConnectionStatus): void {
    connectionStatus.value = status
  }

  function pushToast(message: string, tone: ToastItem['tone'] = 'info'): void {
    const id = `toast_${Date.now()}_${Math.random().toString(16).slice(2)}`
    toasts.value = [...toasts.value.filter((t) => t.message !== message), { id, message, tone }]
    window.setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id)
    }, 3200)
  }

  function dismissToast(id: string): void {
    toasts.value = toasts.value.filter((t) => t.id !== id)
  }

  return {
    connectionStatus,
    toasts,
    dialogOpen,
    setConnectionStatus,
    pushToast,
    dismissToast
  }
})
