// G2 real-API fixture helper: establish a real friendship through the public
// Collaboration endpoints before creating direct rooms/groups or inviting a
// member. No direct SQL, no mocks and no bypass of the friendship gate.
async function request(base, method, path, token, body) {
  const headers = { Accept: 'application/json' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (token) headers.Authorization = `Bearer ${token}`;
  const response = await fetch(`${base}${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(30_000),
  });
  const text = await response.text();
  let json = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  return { status: response.status, json, text };
}

export async function makeFriends(collaborationBase, requester, target) {
  if (!requester?.token || !target?.token) {
    throw new Error('makeFriends requires access tokens for both users');
  }
  const sent = await request(collaborationBase, 'POST', '/v1/contacts/requests', requester.token, {
    target_id: target.id,
  });
  if (sent.status !== 200 && sent.status !== 201) {
    throw new Error(
      `friend request failed: ${sent.status} ${sent.json?.error?.code ?? ''}`,
    );
  }
  const outcome = sent.json?.outcome;
  const pending = sent.json?.request;
  if (outcome === 'accepted' || outcome === 'already_friends') return sent.json;
  if (pending?.status === 'accepted') return sent.json;
  if (!pending?.id) {
    throw new Error(`friend request returned unexpected outcome: ${outcome ?? 'missing'}`);
  }
  const accepted = await request(
    collaborationBase,
    'POST',
    `/v1/contacts/requests/${pending.id}/accept`,
    target.token,
  );
  if (accepted.status !== 200) {
    throw new Error(
      `friend accept failed: ${accepted.status} ${accepted.json?.error?.code ?? ''}`,
    );
  }
  return accepted.json;
}

export async function makeFriendsWithEach(collaborationBase, accounts) {
  for (let left = 0; left < accounts.length; left += 1) {
    for (let right = left + 1; right < accounts.length; right += 1) {
      await makeFriends(collaborationBase, accounts[left], accounts[right]);
    }
  }
}
