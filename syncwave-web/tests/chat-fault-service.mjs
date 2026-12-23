import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const control = fileURLToPath(new URL('./chat-native-fault-control.ps1', import.meta.url));
const fixturePorts = { collaboration: 38102, 'gateway-b': 38104, files: 38105 };

export function chatFaultService({ role, endpoint, container }) {
  const fixture = process.env.SYNCWAVE_TEST_NATIVE_FIXTURE;
  const nativeEndpoint = `http://127.0.0.1:${fixturePorts[role]}`;
  if (endpoint === nativeEndpoint) {
    assert.ok(fixture, 'set SYNCWAVE_TEST_NATIVE_FIXTURE for the native fault endpoint');
  }
  if (fixture) assert.equal(endpoint, nativeEndpoint);
  const nativeArguments = action => ['-NoProfile', '-File', control, '-FixtureRoot', fixture, '-Role', role, '-Action', action];
  function nativeRunning() {
    try {
      execFileSync('pwsh', nativeArguments('status'), { windowsHide: true, timeout: 15000 });
      return true;
    } catch (error) {
      if (error.status === 3) return false;
      throw error;
    }
  }

  async function waitForHealth(healthy) {
    const deadline = Date.now() + 30000;
    while (Date.now() < deadline) {
      const response = await fetch(`${endpoint}/health/ready`, { signal: AbortSignal.timeout(1000) }).catch(() => null);
      if (Boolean(response?.ok) === healthy) return;
      await delay(200);
    }
    throw new Error(`${role} did not become ${healthy ? 'ready' : 'unavailable'}`);
  }

  const docker = (...arguments_) => execFileSync('wsl', [
    '-d', process.env.SYNCWAVE_WSL_DISTRO ?? 'Ubuntu-22.04', '--exec', 'docker', ...arguments_, container,
  ], { windowsHide: true, timeout: 30000 });

  return {
    async stop() {
      if (fixture) execFileSync('pwsh', nativeArguments('down'), { windowsHide: true, timeout: 15000 });
      else if (role === 'gateway-b') docker('stop', '-t', '1');
      else docker('stop');
      await waitForHealth(false);
    },
    async start() {
      if (!fixture) {
        docker('start');
        await waitForHealth(true);
        return;
      }
      if (!nativeRunning()) {
        execFileSync('pwsh', nativeArguments('start-detached'), { windowsHide: true, stdio: 'ignore', timeout: 15000 });
      }
      await waitForHealth(true);
    },
  };
}
