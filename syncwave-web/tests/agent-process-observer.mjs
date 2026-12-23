import { spawn } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./agent-process-observer.ps1', import.meta.url));

export async function observeAgentProcesses(roots, executable, reportPath, endsAt) {
  if (process.platform !== 'win32' || roots.some(pid => !Number.isSafeInteger(pid) || pid < 1)) {
    return { status: 'unavailable', reason: 'missing_windows_test_process' };
  }
  try {
    await writeFile(reportPath, '', { flag: 'wx' });
  } catch {
    return { status: 'unavailable', reason: 'process_report_path_unusable' };
  }
  const env = { ...process.env };
  for (const key of ['SYNCWAVE_TEST_AGENT_OPENAI_KEY', 'OPENAI_API_KEY', 'OPENAI_API_KEY_2', 'PGPASSWORD']) delete env[key];
  const image = path.basename(executable);
  const monitor = spawn('pwsh', ['-NoProfile', '-NonInteractive', '-File', script,
    '-RootPids', roots.join(','), '-AppImage', image, '-EndsAt', String(endsAt), '-ReportPath', reportPath],
  { windowsHide: true, env, stdio: ['ignore', 'ignore', 'ignore'] });
  const exit = await new Promise(resolve => {
    monitor.once('error', () => resolve(null));
    monitor.once('exit', code => resolve(code));
  });
  if (exit !== 0) return { status: 'unavailable', reason: 'windows_process_observer_failed', exit };

  let samples;
  try {
    samples = (await readFile(reportPath, 'utf8')).trim().split('\n').filter(Boolean).map(line => JSON.parse(line));
  } catch {
    return { status: 'unavailable', reason: 'missing_process_samples' };
  }
  const app = path.basename(image, '.exe').toLowerCase();
  const groups = [
    ['desktop', process => process.image.toLowerCase() === app],
    ['codex', process => process.image === 'codex-app-server-x86_64-pc-windows-msvc'],
  ];
  const peaks = Object.fromEntries(groups.map(([role, matches]) => {
    const scoped = samples.map(sample => sample.processes.filter(matches));
    const peak = {
      samplesWithProcesses: scoped.filter(group => group.length > 0).length,
      maxProcesses: Math.max(0, ...scoped.map(group => group.length)),
      rssBytes: Math.max(0, ...scoped.map(group => group.reduce((total, process) => total + process.rssBytes, 0))),
      privateBytes: Math.max(0, ...scoped.map(group => group.reduce((total, process) => total + process.privateBytes, 0))),
    };
    return [role, peak];
  }));
  const settled = samples.slice(-3).length === 3 && samples.slice(-3)
    .every(sample => !sample.runnerAlive && sample.racedProcesses === 0 && sample.processes.length === 0);
  return { status: peaks.desktop.samplesWithProcesses && peaks.codex.samplesWithProcesses && settled ? 'observed' : 'incomplete',
    samples: samples.length, firstAt: samples[0]?.at, lastAt: samples.at(-1)?.at, peaks, settled };
}
