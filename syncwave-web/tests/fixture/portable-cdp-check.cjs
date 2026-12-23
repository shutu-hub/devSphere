/* eslint-disable @typescript-eslint/no-require-imports */
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const portable = process.argv[2];
const evidenceDir = process.argv[3];
const cdpPort = 9333;
const log = [];
const env = {
  ...process.env,
  SYNCWAVE_IDENTITY_ENDPOINT: 'http://127.0.0.1:17999',
  SYNCWAVE_COLLABORATION_ENDPOINT: 'http://127.0.0.1:17998',
  SYNCWAVE_REALTIME_ENDPOINT: 'http://127.0.0.1:17997',
};
delete env.ELECTRON_RUN_AS_NODE;
const launcher = spawn(portable, [`--remote-debugging-port=${cdpPort}`], { env, detached: true, stdio: 'ignore', windowsHide: false });
log.push(`launcher_pid=${launcher.pid}`);
launcher.unref();

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
async function waitForCdp() {
  for (let i = 0; i < 60; i++) {
    await sleep(1000);
    try {
      const response = await fetch(`http://127.0.0.1:${cdpPort}/json/version`);
      if (response.ok) return await response.json();
    } catch {}
  }
  throw new Error('CDP endpoint did not become available');
}

(async () => {
  try {
    const version = await waitForCdp();
    log.push(`cdp_browser=${version.Browser}`);
    const { chromium } = require(path.resolve('node_modules/playwright'));
    const browser = await chromium.connectOverCDP(`http://127.0.0.1:${cdpPort}`);
    const contexts = browser.contexts();
    if (!contexts.length) throw new Error('no CDP browser context');
    let page;
    for (let i = 0; i < 20 && !page; i++) {
      for (const context of contexts) for (const candidate of context.pages()) {
        if ((await candidate.title()).includes('同频')) { page = candidate; break; }
      }
      if (!page) await sleep(500);
    }
    if (!page) throw new Error('no local 同频 page');
    log.push(`page_title=${await page.title()}`);
    await page.getByRole('heading', { name: '新的连接，从同频开始。' }).waitFor({ timeout: 15000 });
    for (const [id, label] of [['identity', '身份服务'], ['collaboration', '协作服务'], ['realtime', '实时服务']]) {
      await page.getByRole('button', { name: `检查${label}` }).click();
      await page.waitForFunction(id => document.querySelector(`[data-service="${id}"]`)?.dataset.state === 'unavailable', id, { timeout: 10000 });
      log.push(`${id}_state=unavailable`);
    }
    log.push(`has_network_error_text=${await page.getByText('无法连接服务，请确认后端已启动。').count()}`);
    log.push(`has_node_require=${await page.evaluate(() => typeof window.require)}`);
    log.push(`has_syncwave_bridge=${await page.evaluate(() => typeof window.syncwave?.checkHealth)}`);
    await page.screenshot({ path: path.join(evidenceDir, 'portable-error-state.png') });
    log.push('portable_error_state=verified');
    await browser.close();
  } catch (error) {
    log.push(`error=${error.message}`);
    process.exitCode = 1;
  } finally {
    fs.writeFileSync(path.join(evidenceDir, 'k14-portable-error-state.txt'), log.join('\n') + '\n');
    console.log(log.join('\n'));
    spawn('taskkill', ['/PID', String(launcher.pid), '/T', '/F'], { stdio: 'ignore' });
  }
})();
