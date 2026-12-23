export const chatKeys = {
  rooms: ['chat', 'rooms'] as const,
  activeCalls: ['chat', 'active-calls'] as const,
  callParticipants: (callId: string) => ['chat', 'active-calls', 'participants', callId] as const,
  messages: (roomId: string) => ['chat', 'rooms', roomId, 'messages'] as const,
  members: (roomId: string) => ['chat', 'rooms', roomId, 'members'] as const,
  roomInfo: (roomId: string) => ['chat', 'rooms', roomId, 'info'] as const,
  profile: (userId: string) => ['chat', 'users', userId] as const,
  contacts: ['chat', 'contacts'] as const,
  friendRequests: ['chat', 'friend-requests'] as const,
  blocks: ['chat', 'blocks'] as const,
  fileMessage: (roomId: string, messageId: string, fileId: string) =>
    ['chat', 'files', 'message', roomId, messageId, fileId] as const,
  fileMessagePrefix: (roomId: string, messageId: string) =>
    ['chat', 'files', 'message', roomId, messageId] as const,
  fileRoomPrefix: (roomId: string) =>
    ['chat', 'files', 'message', roomId] as const,
  stickerFavorites: ['chat', 'stickers', 'favorites'] as const,
  stickerFavoriteFile: (fileId: string) => ['chat', 'stickers', 'favorites', 'file', fileId] as const,
};
