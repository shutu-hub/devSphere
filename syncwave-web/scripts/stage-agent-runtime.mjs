import { randomBytes } from 'node:crypto';
import { copyFile, lstat, mkdir, rename, rm, rmdir } from 'node:fs/promises';
import path from 'node:path';
import { CODEX_RUNTIME_NAME, verifyCodexRuntime } from '../electron/agent-codex-client.ts';

const [runtime, unpacked, license] = process.argv.slice(2);
if (!runtime || !unpacked || !license) {
  throw new Error('Usage: node scripts/stage-agent-runtime.mjs <pinned Codex executable> <win-unpacked> <upstream license>');
}
const executable = path.resolve(runtime);
if (!await verifyCodexRuntime(executable)) throw new Error('The runtime must match the pinned official Windows executable');
const resources = path.join(path.resolve(unpacked), 'resources');
const packaged = await lstat(path.join(resources, 'app.asar'));
if (!packaged.isFile()) throw new Error('Expected a built Electron unpacked package');
const target = path.join(resources, 'agent-runtime');
const stage = path.join(resources, `.agent-runtime-${randomBytes(10).toString('hex')}`);
await mkdir(stage);
try {
  const copy = path.join(stage, CODEX_RUNTIME_NAME);
  await copyFile(executable, copy);
  if (!await verifyCodexRuntime(copy)) throw new Error('Runtime changed during staging');
  await copyFile(path.resolve(license), path.join(stage, 'LICENSE'));
  await rename(stage, target);
  console.log('Packaged the verified Windows Agent runtime');
} catch (error) {
  await rm(path.join(stage, CODEX_RUNTIME_NAME), { force: true });
  await rm(path.join(stage, 'LICENSE'), { force: true });
  await rmdir(stage).catch(() => {});
  throw error;
}
