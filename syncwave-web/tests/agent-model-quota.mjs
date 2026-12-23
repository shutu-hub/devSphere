const endpoint = 'https://best-api.huggingclaw.store/v1/responses';
const scopedModel = 'deepseek-flash';

const quotaHeaders = [
  'ratelimit-limit', 'ratelimit-remaining', 'ratelimit-reset',
  'x-ratelimit-limit', 'x-ratelimit-remaining', 'x-ratelimit-reset',
  'x-ratelimit-limit-requests', 'x-ratelimit-remaining-requests', 'x-ratelimit-reset-requests',
  'x-ratelimit-limit-tokens', 'x-ratelimit-remaining-tokens', 'x-ratelimit-reset-tokens',
  'retry-after',
];

export function quotaMetadata(headers) {
  const observed = {};
  const unsupported = [];
  for (const name of quotaHeaders) {
    const value = headers.get(name);
    if (value === null) continue;
    // Record counts and durations only. Never record credentials, request IDs,
    // arbitrary provider headers or response bodies.
    if (value.length <= 80 &&
        /^(?:[0-9]+(?:\.[0-9]+)?|(?:[0-9]+(?:\.[0-9]+)?(?:ms|s|m|h|d))+)$/i.test(value.trim())) {
      observed[name] = value.trim();
    } else {
      unsupported.push(name);
    }
  }
  return { observed, unsupported };
}

export async function observeRelayQuota(key, model) {
  const at = Date.now();
  if (!key || model !== scopedModel) return { at, status: 'not_configured_for_authorized_relay' };
  try {
    const response = await fetch(endpoint, {
      method: 'POST',
      redirect: 'error',
      signal: AbortSignal.timeout(20000),
      headers: { Authorization: `Bearer ${key}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        model: scopedModel, stream: true, store: false,
        input: [{ type: 'message', role: 'user', content: [{ type: 'input_text', text: 'Reply with the word test.' }] }],
      }),
    });
    const metadata = quotaMetadata(response.headers);
    await response.body?.cancel().catch(() => {});
    const advertised = Object.keys(metadata.observed).length > 0;
    return {
      at, httpStatus: response.status, model: scopedModel, ...metadata,
      status: !response.ok ? 'provider_rejected_probe' :
        advertised ? 'advertised' : metadata.unsupported.length ? 'unsupported_header_format' : 'no_quota_headers',
    };
  } catch {
    return { at, model: scopedModel, status: 'relay_probe_unavailable' };
  }
}
