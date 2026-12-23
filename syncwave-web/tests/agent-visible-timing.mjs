import assert from 'node:assert/strict';

export async function installRuntimeDeltaObserver(app) {
  await app.evaluate(() => {
    const runtime = 'codex-app-server-x86_64-pc-windows-msvc.exe';
    const { ChildProcess } = process.getBuiltinModule('node:child_process');
    const { createHash } = process.getBuiltinModule('node:crypto');
    const path = process.getBuiltinModule('node:path');
    const spawn = ChildProcess.prototype.spawn;
    const prompts = new Map();
    const failures = new Set([
      'unauthorized', 'badRequest', 'modelNotFound', 'rateLimitExceeded', 'usageLimitExceeded',
      'serverOverloaded', 'internalServerError', 'httpConnectionFailed', 'responseStreamConnectionFailed',
      'responseStreamDisconnected', 'responseTooManyFailedAttempts', 'sandboxError',
    ]);
    globalThis.agentTimingPrompts = prompts;
    ChildProcess.prototype.spawn = function (options) {
      const started = spawn.call(this, options);
      if (path.basename(options.file) !== runtime) return started;

      const threads = new Map();
      const write = this.stdin.write;
      this.stdin.write = function (chunk, ...args) {
        // The production client writes each outbound frame as one line. Observe
        // tracked turn/start only, leaving all other frames untouched.
        if (typeof chunk === 'string' && chunk.includes('"method":"turn/start"')) {
          try {
            const { params } = JSON.parse(chunk);
            const sample = prompts.get(params?.input?.[0]?.text);
            if (sample) {
              sample.runtimeSubmitAtMs = performance.timeOrigin + performance.now();
              threads.set(params.threadId, sample);
            }
          } catch {
            // The production parser owns validation and error handling.
          }
        }
        return write.call(this, chunk, ...args);
      };
      let pending = Buffer.alloc(0);
      this.stdout.prependListener('data', chunk => {
        if (!threads.size) {
          pending = Buffer.alloc(0);
          return;
        }
        const at = performance.timeOrigin + performance.now();
        pending = Buffer.concat([pending, chunk]);
        let newline = pending.indexOf(10);
        while (newline >= 0) {
          const line = pending.subarray(0, newline);
          pending = pending.subarray(newline + 1);
          if (line.includes('item/agentMessage/delta') || line.includes('item/completed') || line.includes('turn/completed')) {
            try {
              const { method, params } = JSON.parse(line.toString('utf8'));
              const sample = threads.get(params?.threadId);
              if (sample && method === 'item/agentMessage/delta' &&
                  sample.runtimeDeltaAtMs === undefined && params.delta.trim()) {
                sample.runtimeDeltaAtMs = at;
              }
              if (sample && method === 'item/agentMessage/delta') {
                sample.runtimeDeltaItems ??= {};
                const id = params.itemId;
                if (typeof id === 'string' && typeof params.delta === 'string') {
                  sample.runtimeDeltaItems[id] = (sample.runtimeDeltaItems[id] ?? 0) + Buffer.byteLength(params.delta);
                }
              }
              if (sample && method === 'item/completed' && params.item?.type === 'agentMessage' &&
                  typeof params.item.text === 'string') {
                sample.runtimeFinalItems ??= [];
                sample.runtimeFinalItems.push({
                  id: params.item.id, bytes: Buffer.byteLength(params.item.text),
                  sha256: createHash('sha256').update(params.item.text).digest('hex'),
                });
              }
              if (sample && method === 'turn/completed') {
                const turn = params.turn;
                sample.runtimeTerminal = ['completed', 'interrupted', 'failed'].includes(turn?.status) ? turn.status : 'unknown';
                const info = turn?.error?.codexErrorInfo;
                if (info) {
                  const kind = typeof info === 'string' ? info : Object.keys(info)[0];
                  sample.runtimeFailure = failures.has(kind) ? kind : 'unclassified';
                  const status = failures.has(kind) && typeof info === 'object' ? info[kind]?.httpStatusCode : null;
                  if (Number.isInteger(status) && status >= 100 && status <= 599) sample.runtimeHttpStatus = status;
                }
                threads.delete(params.threadId);
              }
            } catch {
              // The production parser owns validation and error handling.
            }
          }
          newline = pending.indexOf(10);
        }
        if (pending.length > 2 * 1024 * 1024) pending = Buffer.alloc(0);
      });
      return started;
    };
  });
}

export async function trackRuntimeQuestion(app, question) {
  await app.evaluate((_electron, prompt) => {
    globalThis.agentTimingPrompts.set(prompt, {});
  }, question);
}

export async function runtimeQuestionOutcome(app, question) {
  return app.evaluate((_electron, prompt) => globalThis.agentTimingPrompts.get(prompt), question);
}

export async function watchVisibleReply(app, page, question, threadId) {
  await trackRuntimeQuestion(app, question);
  await page.evaluate(({ prompt, threadId }) => {
    const log = document.querySelector('[role="log"][aria-label="Agent 消息"]');
    if (!log) throw new Error('Agent chat log not mounted');
    const sample = {};
    let firstText;
    let runId;
    let pendingFrame = 0;
    function observeFrame() {
      pendingFrame = 0;
      const userRows = [...log.querySelectorAll('[data-slot="message"][data-align="end"]')];
      const user = userRows.findLast(row => row.textContent.trim() === prompt);
      let reply = user?.nextElementSibling;
      while (reply?.matches('[role="status"]')) reply = reply.nextElementSibling;
      if (!reply?.matches('[data-slot="message"][data-align="start"]')) return;
      const bubble = reply.querySelector('[data-slot="bubble-content"]');
      if (!bubble?.textContent.includes(firstText) ||
          !bubble.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return;
      const messageBounds = bubble.getBoundingClientRect();
      const logBounds = log.getBoundingClientRect();
      if (!messageBounds.width || !messageBounds.height ||
          messageBounds.bottom <= Math.max(0, logBounds.top) ||
          messageBounds.top >= Math.min(window.innerHeight, logBounds.bottom)) return;
      sample.visibleFrameAtMs = performance.timeOrigin + performance.now();
      observer.disconnect();
      unsubscribe();
    }
    function schedule() {
      if (firstText && !pendingFrame && sample.visibleFrameAtMs === undefined) {
        pendingFrame = requestAnimationFrame(observeFrame);
      }
    }
    const observer = new MutationObserver(schedule);
    observer.observe(log, { childList: true, subtree: true, characterData: true });
    log.addEventListener('scroll', schedule);
    const unsubscribe = window.syncwave.agent.onRun(event => {
      if (threadId && event.threadId !== threadId) return;
      if (event.type === 'started' && !runId) runId = event.runId;
      if (event.runId === runId && event.type === 'delta' && !firstText && event.text.trim()) {
        firstText = event.text.trim();
        sample.rendererDeltaAtMs = performance.timeOrigin + performance.now();
        schedule();
      }
    });
    globalThis.agentVisibleTiming = {
      sample,
      cleanup() {
        observer.disconnect();
        unsubscribe();
        cancelAnimationFrame(pendingFrame);
        log.removeEventListener('scroll', schedule);
      },
    };
  }, { prompt: question, threadId });

  return async () => {
    try {
      await page.waitForFunction(() => Number.isFinite(globalThis.agentVisibleTiming?.sample.visibleFrameAtMs),
        undefined, { timeout: 15000 });
      const main = await app.evaluate((_electron, prompt) => {
        const sample = globalThis.agentTimingPrompts.get(prompt);
        globalThis.agentTimingPrompts.delete(prompt);
        return sample;
      }, question);
      const view = await page.evaluate(() => globalThis.agentVisibleTiming.sample);
      for (const time of [main?.runtimeSubmitAtMs, main?.runtimeDeltaAtMs, view.rendererDeltaAtMs, view.visibleFrameAtMs]) {
        assert.ok(Number.isFinite(time), 'missing clock at one measured Agent boundary');
      }
      const runtimeFirstDeltaMs = main.runtimeDeltaAtMs - main.runtimeSubmitAtMs;
      const runtimeToRendererMs = view.rendererDeltaAtMs - main.runtimeDeltaAtMs;
      const rendererToVisibleFrameMs = view.visibleFrameAtMs - view.rendererDeltaAtMs;
      for (const span of [runtimeFirstDeltaMs, runtimeToRendererMs, rendererToVisibleFrameMs]) {
        assert.ok(span >= 0, 'Agent observation clocks must preserve arrival order');
      }
      return { ...main, ...view, runtimeFirstDeltaMs, runtimeToRendererMs, rendererToVisibleFrameMs };
    } finally {
      await page.evaluate(() => globalThis.agentVisibleTiming.cleanup());
    }
  };
}
