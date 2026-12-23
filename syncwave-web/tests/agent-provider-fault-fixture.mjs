import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createReadStream } from 'node:fs';
import { cp, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import path from 'node:path';

const [source, fixtureRoot] = process.argv.slice(2).map(value => path.resolve(value));
assert.ok(source && fixtureRoot, 'pass the verified unpacked package and an isolated artifact directory');
assert.equal(process.platform, 'win32');
const require = createRequire(import.meta.url);
const builder = createRequire(require.resolve('electron-builder'));
const asar = createRequire(builder.resolve('app-builder-lib'))('@electron/asar');
const root = await mkdtemp(path.join(fixtureRoot, 'agent-provider-http-fault-'));
const staging = path.join(root, 'win-unpacked');
await cp(source, staging, { recursive: true, errorOnExist: true, force: false });
const appArchive = path.join(staging, 'resources', 'app.asar');
const upstreamArchive = path.join(source, 'resources', 'app.asar');
const appSource = path.join(root, 'app-extracted');
asar.extractAll(appArchive, appSource);
const mainFile = path.join(appSource, 'dist-electron', 'main.cjs');
const main = await readFile(mainFile, 'utf8');
const fixedEndpoint = 'model_providers.syncwave-openai.base_url="https://api.openai.com/v1"';
assert.equal(main.split(fixedEndpoint).length, 2, 'expected exactly one fixed production provider config');

const key = 'sk-fixture-' + randomBytes(24).toString('hex');
const requests = [];
let faultStatus;
const server = createServer((request, response) => {
  request.resume();
  if (request.method !== 'POST' || request.url !== '/v1/responses'
    || request.headers.authorization !== `Bearer ${key}`) {
    requests.push({ unexpected: true });
    response.writeHead(400).end();
    return;
  }
  request.once('end', () => {
    requests.push({ status: faultStatus });
    response.writeHead(faultStatus, { 'content-type': 'application/json' });
    response.end(JSON.stringify({ error: { message: 'Controlled provider failure',
      type: faultStatus === 429 ? 'rate_limit_error' : 'server_error' } }));
  });
});

async function sha256(file) {
  const hash = createHash('sha256');
  for await (const bytes of createReadStream(file)) hash.update(bytes);
  return hash.digest('hex');
}

server.listen(0, '127.0.0.1');
try {
  await once(server, 'listening');
  const localEndpoint = `model_providers.syncwave-openai.base_url="http://127.0.0.1:${server.address().port}/v1"`;
  await writeFile(mainFile, main.replace(fixedEndpoint, localEndpoint));
  await asar.createPackage(appSource, appArchive);
  console.log(JSON.stringify({ root, upstreamAsarSha256: await sha256(upstreamArchive),
    fixtureAsarSha256: await sha256(appArchive), executableSha256: await sha256(path.join(staging, '同频.exe')),
    runtimeSha256: await sha256(path.join(staging, 'resources', 'agent-runtime', 'codex-app-server-x86_64-pc-windows-msvc.exe')) }));

  const env = { ...process.env, SYNCWAVE_TEST_EXECUTABLE: path.join(staging, '同频.exe'),
    SYNCWAVE_TEST_AGENT_OPENAI_KEY: key, SYNCWAVE_TEST_AGENT_MODEL: 'gpt-5.4-mini',
    SYNCWAVE_TEST_AGENT_EXPECT_AUTH_FAILURE: '1' };
  delete env.OPENAI_API_KEY;
  delete env.OPENAI_API_KEY_2;
  for (const status of [429, 503]) {
    faultStatus = status;
    const start = requests.length;
    const child = spawn(process.execPath, ['--test', 'tests/agent-workspace-provider.e2e.mjs'],
      { env, stdio: 'inherit', windowsHide: true });
    const [exitCode] = await once(child, 'close');
    const observations = requests.slice(start);
    console.log(JSON.stringify({ status, exitCode, observations }));
    assert.equal(exitCode, 0);
    assert.deepEqual(observations, [{ status }, { status }], 'one HTTP attempt per explicit user action');
  }
} finally {
  server.close();
  server.closeAllConnections();
}
