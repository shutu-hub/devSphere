import { Menu, type MenuItemConstructorOptions } from 'electron'
import { formatUiZoom } from '../../shared/zoom'
import { getUiZoom, resetUiZoom, zoomInUi, zoomOutUi } from './zoom'

/**
 * The default Electron menu ships zoom roles that change the page zoom without
 * telling the app, which desyncs the settings row. Install an explicit menu:
 * keep the edit/window roles (copy & paste, minimize, close) and route the zoom
 * accelerators through our persisted zoom state.
 */
export function installAppMenu(): void {
  const isDev = Boolean(process.env.ELECTRON_RENDERER_URL)

  const viewSubmenu: MenuItemConstructorOptions[] = [
    { role: 'reload' },
    ...(isDev
      ? ([{ role: 'forceReload' }, { role: 'toggleDevTools' }] as MenuItemConstructorOptions[])
      : []),
    { type: 'separator' },
    // Shortcuts are handled in the renderer (frameless windows do not reliably
    // dispatch menu accelerators); the labels only advertise them.
    {
      label: `放大界面（Ctrl + =，当前 ${formatUiZoom(getUiZoom())}）`,
      click: () => {
        zoomInUi()
      }
    },
    {
      label: '缩小界面（Ctrl + -）',
      click: () => {
        zoomOutUi()
      }
    },
    {
      label: '恢复默认缩放（Ctrl + 0）',
      click: () => {
        resetUiZoom()
      }
    },
    { type: 'separator' },
    { role: 'togglefullscreen' }
  ]

  const template: MenuItemConstructorOptions[] = [
    { role: 'editMenu' },
    { label: '视图', submenu: viewSubmenu },
    { role: 'windowMenu' }
  ]

  Menu.setApplicationMenu(Menu.buildFromTemplate(template))
}
