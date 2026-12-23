import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { chromium } from 'playwright';

const endpoint = process.env.SYNCWAVE_RTC_R0_BROWSER_URL;
const token = process.env.SYNCWAVE_RTC_R0_BROWSER_TOKEN;
const executablePath = process.env.SYNCWAVE_RTC_R0_CHROMIUM;
if (!endpoint || !/^ws:\/\/127\.0\.0\.1:\d+$/.test(endpoint) || !token || !executablePath) {
  throw new Error('Required isolated RTC browser fixture inputs are missing');
}
delete process.env.SYNCWAVE_RTC_R0_BROWSER_TOKEN;

const fixture = createServer((_request, response) => {
  response.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
  response.end('<!doctype html><html lang="en"><title>RTC RPC fixture</title></html>');
});
await new Promise((resolve, reject) => {
  fixture.once('error', reject);
  fixture.listen(0, '127.0.0.1', resolve);
});
const finished = new Promise(resolve => process.stdin.once('end', resolve));
process.stdin.resume();
let browser;
try {
  browser = await chromium.launch({ executablePath, timeout: 8000 });
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${fixture.address().port}/`, { timeout: 5000 });
  const require = createRequire(import.meta.url);
  await page.addScriptTag({ path: require.resolve('livekit-client') });
  const version = await page.evaluate(async ({ endpoint, token }) => {
    const room = new window.LivekitClient.Room();
    await room.connect(endpoint, token, { websocketTimeout: 4500, peerConnectionTimeout: 5000 });
    room.localParticipant.registerRpcMethod('fixture.echo', async ({ payload }) => `echo:${payload}`);
    return window.LivekitClient.version;
  }, { endpoint, token });
  console.log(`R0_BROWSER_READY chromium=${browser.version()} livekit_client=${version}`);
  await finished;
} catch (error) {
  console.error(`RTC browser probe failed (${error.name})`);
  process.exitCode = 1;
} finally {
  process.stdin.pause();
  await browser?.close();
  await new Promise(resolve => fixture.close(resolve));
}
