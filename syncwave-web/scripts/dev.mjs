import { spawn } from 'node:child_process';
import { createServer } from 'vite';
import { build } from 'esbuild';
import electron from 'electron';

// Managed owner: inherited stdio, no shell, no detached children or proxy path.
await build({ entryPoints: { main: 'electron/main.ts', preload: 'electron/preload.ts' }, bundle: true, platform: 'node', format: 'cjs', target: 'node24', external: ['electron'], outdir: 'dist-electron', outExtension: { '.js': '.cjs' } });
const server = await createServer();
await server.listen();
const env = { ...process.env, SYNCWAVE_DEV_URL: 'http://127.0.0.1:5173' };
delete env.ELECTRON_RUN_AS_NODE;
const electronBinary = process.env.SYNCWAVE_DEV_ELECTRON_BINARY || electron;
const child = spawn(electronBinary, ['.'], { env, stdio: 'inherit', windowsHide: false });
let stopping = false;
async function shutdown(code) {
  if (stopping) return;
  stopping = true;
  await server.close();
  if (child.exitCode === null) child.kill();
  process.exitCode = code;
}
child.on('exit', code => void shutdown(code ?? 1));
child.on('error', error => { console.error(error); void shutdown(1); });
process.on('SIGINT', () => void shutdown(0));
process.on('SIGTERM', () => void shutdown(0));
