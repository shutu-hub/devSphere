// eslint-disable-next-line @typescript-eslint/no-require-imports -- Electron loads this fixture as CommonJS.
const { app, BrowserWindow } = require('electron');

if (process.env.SYNCWAVE_RTC_FIXTURE_PROFILE) {
  app.setPath('userData', process.env.SYNCWAVE_RTC_FIXTURE_PROFILE);
}

app.whenReady().then(async () => {
  const fixture = new URL(process.env.SYNCWAVE_RTC_FIXTURE_URL);
  if (fixture.hostname !== '127.0.0.1' || fixture.protocol !== 'http:') {
    throw new Error('Expected isolated loopback fixture');
  }
  const window = new BrowserWindow({
    show: false,
    webPreferences: {
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      webSecurity: true,
      backgroundThrottling: false,
      offscreen: true,
    },
  });
  window.webContents.session.setPermissionRequestHandler((_contents, _permission, callback) => callback(false));
  window.webContents.session.setPermissionCheckHandler(() => false);
  window.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  window.webContents.on('will-navigate', (event, url) => {
    if (url !== fixture.href) event.preventDefault();
  });
  await window.loadURL(fixture.href);
});

app.on('window-all-closed', () => app.quit());
