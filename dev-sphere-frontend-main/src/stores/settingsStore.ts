import { defineStore } from 'pinia'
import { ref } from 'vue'
import type { PersonalProfileExtras } from '../features/settings/personalCenter'

export type SendKey = 'enter' | 'ctrl-enter'

const DEFAULTS = {
  sendKey: 'enter' as SendKey,
  hideMessagePreview: false,
  doNotDisturb: false,
  closeToTray: false,
  desktopNotifications: true,
  downloadDirectoryLabel: '系统默认下载目录'
}

export const useSettingsStore = defineStore('desktop-settings', () => {
  const sendKey = ref<SendKey>(DEFAULTS.sendKey)
  const hideMessagePreview = ref(DEFAULTS.hideMessagePreview)
  const doNotDisturb = ref(DEFAULTS.doNotDisturb)
  const closeToTray = ref(DEFAULTS.closeToTray)
  const desktopNotifications = ref(DEFAULTS.desktopNotifications)
  const downloadDirectoryLabel = ref(DEFAULTS.downloadDirectoryLabel)
  const profileExtras = ref<PersonalProfileExtras>({})

  function update(
    patch: Partial<{
      sendKey: SendKey
      hideMessagePreview: boolean
      doNotDisturb: boolean
      closeToTray: boolean
      desktopNotifications: boolean
      downloadDirectoryLabel: string
    }>
  ): void {
    if (patch.sendKey) sendKey.value = patch.sendKey
    if (patch.hideMessagePreview != null) hideMessagePreview.value = patch.hideMessagePreview
    if (patch.doNotDisturb != null) doNotDisturb.value = patch.doNotDisturb
    if (patch.closeToTray != null) closeToTray.value = patch.closeToTray
    if (patch.desktopNotifications != null) {
      desktopNotifications.value = patch.desktopNotifications
    }
    if (patch.downloadDirectoryLabel) {
      downloadDirectoryLabel.value = patch.downloadDirectoryLabel
    }
  }

  function updateProfileExtras(patch: PersonalProfileExtras): void {
    profileExtras.value = {
      ...profileExtras.value,
      ...patch,
      tags: patch.tags ? [...patch.tags] : profileExtras.value.tags
    }
  }

  function resetPreferences(): void {
    sendKey.value = DEFAULTS.sendKey
    hideMessagePreview.value = DEFAULTS.hideMessagePreview
    doNotDisturb.value = DEFAULTS.doNotDisturb
    closeToTray.value = DEFAULTS.closeToTray
    desktopNotifications.value = DEFAULTS.desktopNotifications
  }

  return {
    sendKey,
    hideMessagePreview,
    doNotDisturb,
    closeToTray,
    desktopNotifications,
    downloadDirectoryLabel,
    profileExtras,
    update,
    updateProfileExtras,
    resetPreferences
  }
})
