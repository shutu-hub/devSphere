export const room = '9007199254740993001';
export const account = '9007199254740993002';
export const pendingInput = {
  roomId: room,
  clientMsgId: 'client-1',
  content: 'original',
  createdAt: '2026-12-16T00:00:00Z',
};
export const pendingAck = {
  messageId: '9007199254740993003',
  createdAt: '2026-12-16T00:00:00Z',
};
export function message(id, room_seq, version = 1, overrides = {}) {
  return {
    id, room_id: room, room_seq, sender_id: account, client_msg_id: `client-${id}`,
    content_type: 'text/plain', content: `content-${id}`, version,
    recalled_at: null, recalled_by: null, created_at: '2026-12-16T00:00:00Z',
    updated_at: '2026-12-16T00:00:00Z', ...overrides,
  };
}
