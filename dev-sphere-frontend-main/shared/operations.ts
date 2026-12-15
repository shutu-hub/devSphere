import {
  API_OPERATIONS,
  createAppError,
  type ApiInputMap,
  type ApiOperation,
  type ApiOutputMap,
  type AppError
} from './contracts'

export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'

/** Where the path is resolved from RuntimeConfig. */
export type ApiFamily = 'legacy' | 'im' | 'auth'

export type OperationDefinition = {
  operation: ApiOperation
  description: string
  phase: 'phase-b' | 'phase-a-unsupported'
  method: HttpMethod
  /**
   * Path relative to family base.
   * - legacy: under httpBaseUrl (includes /devSphere/...)
   * - im: under imBaseUrl (e.g. /conversations)
   * - auth: absolute-ish under auth hosts via full path on httpBaseUrl when needed
   * Supports `{roomId}` / `{messageId}` / `{noticeId}` placeholders.
   */
  path: string
  family: ApiFamily
  /** legacy Result envelope vs raw im/v1 / desktop session objects */
  envelope: 'result' | 'none'
}

export const OPERATION_CATALOG: OperationDefinition[] = [
  {
    operation: 'rooms.list',
    description: 'List conversations (im/v1)',
    phase: 'phase-b',
    method: 'GET',
    path: '/conversations',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'rooms.detail',
    description: 'Conversation detail (im/v1)',
    phase: 'phase-b',
    method: 'GET',
    path: '/conversations/{roomId}',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'rooms.hide',
    description: 'Hide conversation via preferences',
    phase: 'phase-b',
    method: 'PATCH',
    path: '/conversations/{roomId}/preferences',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'rooms.delete',
    description: 'Delete conversation (legacy)',
    phase: 'phase-b',
    method: 'DELETE',
    path: '/devSphere/chat/conversation',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'rooms.read',
    description: 'Explicit read cursor',
    phase: 'phase-b',
    method: 'POST',
    path: '/conversations/{roomId}/read',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.history',
    description: 'Message history page (im/v1)',
    phase: 'phase-b',
    method: 'GET',
    path: '/rooms/{roomId}/messages',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.send',
    description: 'HTTP send message (im/v1)',
    phase: 'phase-b',
    method: 'POST',
    path: '/messages',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.search',
    description: 'Search history in room',
    phase: 'phase-b',
    method: 'GET',
    path: '/rooms/{roomId}/search',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.recall',
    description: 'Recall message',
    phase: 'phase-b',
    method: 'POST',
    path: '/rooms/{roomId}/messages/{messageId}/recall',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.delete',
    description: 'Delete message for me (im/v1)',
    phase: 'phase-b',
    method: 'DELETE',
    path: '/rooms/{roomId}/messages/{messageId}',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.batchDelete',
    description: 'Batch delete messages for me (im/v1)',
    phase: 'phase-b',
    method: 'POST',
    path: '/rooms/{roomId}/messages/batch-delete',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.forward',
    description: 'Forward messages to target rooms (im/v1)',
    phase: 'phase-b',
    method: 'POST',
    path: '/rooms/{sourceRoomId}/messages/forward',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.translate',
    description: 'Translate a message (im/v1)',
    phase: 'phase-b',
    method: 'POST',
    path: '/rooms/{roomId}/messages/{messageId}/translate',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'favorites.create',
    description: 'Favorite a message (im/v1)',
    phase: 'phase-b',
    method: 'POST',
    path: '/favorites',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'favorites.remove',
    description: 'Remove a favorite (im/v1)',
    phase: 'phase-b',
    method: 'DELETE',
    path: '/favorites/{messageId}',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'favorites.list',
    description: 'Favorite list, cursor paginated (im/v1)',
    phase: 'phase-b',
    method: 'GET',
    path: '/favorites',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'reminders.create',
    description: 'Create a message reminder (im/v1)',
    phase: 'phase-b',
    method: 'POST',
    path: '/reminders',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'reminders.cancel',
    description: 'Cancel a reminder (im/v1)',
    phase: 'phase-b',
    method: 'DELETE',
    path: '/reminders/{reminderId}',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'reminders.list',
    description: 'Reminder list, cursor paginated (im/v1)',
    phase: 'phase-b',
    method: 'GET',
    path: '/reminders',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'messages.clear',
    description: 'Personal clear history',
    phase: 'phase-b',
    method: 'POST',
    path: '/conversations/{roomId}/clear',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'contacts.list',
    description: 'Friend list',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/chat/friend/list/vo',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'contacts.searchAddable',
    description: 'Search addable users/groups',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/chat/search/addable',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'contacts.applyFriend',
    description: 'Send friend request',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/notice/add/friend',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'contacts.remark',
    description: 'Update friend remark',
    phase: 'phase-b',
    method: 'PUT',
    path: '/devSphere/friend/remark',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'contacts.delete',
    description: 'Delete friend',
    phase: 'phase-b',
    method: 'DELETE',
    path: '/devSphere/friend/delete',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.create',
    description: 'Create group',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/chat/group/create',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.detail',
    description: 'Group detail',
    phase: 'phase-b',
    method: 'GET',
    path: '/devSphere/group/detail',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.members',
    description: 'Group members',
    phase: 'phase-b',
    method: 'GET',
    path: '/devSphere/group/members',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.update',
    description: 'Update group',
    phase: 'phase-b',
    method: 'PUT',
    path: '/devSphere/group/update',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.invite',
    description: 'Invite to group',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/group/invite',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.kick',
    description: 'Kick from group',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/group/kick',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'groups.quit',
    description: 'Quit group',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/group/quit',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'notifications.list',
    description: 'Notice list',
    phase: 'phase-b',
    method: 'GET',
    path: '/devSphere/notice/messageNotice/list',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'notifications.read',
    description: 'Mark notice read',
    phase: 'phase-b',
    method: 'GET',
    path: '/devSphere/notice/messageNotice/read',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'notifications.handle',
    description: 'Handle notice',
    phase: 'phase-b',
    method: 'POST',
    path: '/devSphere/notice/messageNotice/handle',
    family: 'legacy',
    envelope: 'result'
  },
  {
    operation: 'session.profile',
    description: 'Current user profile',
    phase: 'phase-b',
    method: 'GET',
    path: '/info',
    family: 'auth',
    envelope: 'result'
  },
  {
    operation: 'session.updateProfile',
    description: 'Update profile',
    phase: 'phase-b',
    method: 'PUT',
    path: '',
    family: 'auth',
    envelope: 'result'
  },
  {
    operation: 'users.profile',
    description: 'Other user profile (auth user detail)',
    phase: 'phase-b',
    method: 'GET',
    path: '/getById',
    family: 'auth',
    envelope: 'result'
  },
  {
    operation: 'files.upload',
    description: 'Upload staged file (IM private attachment)',
    phase: 'phase-b',
    method: 'POST',
    path: '/attachments',
    family: 'legacy',
    envelope: 'none'
  },
  {
    operation: 'calls.iceServers',
    description: 'Call ICE servers (STUN/TURN, temporary TURN credentials)',
    phase: 'phase-b',
    method: 'GET',
    path: '/calls/ice-servers',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'calls.create',
    description: 'Create a call session (idempotent by clientMutationId)',
    phase: 'phase-b',
    method: 'POST',
    path: '/calls',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'calls.detail',
    description: 'Call session detail (participants only)',
    phase: 'phase-b',
    method: 'GET',
    path: '/calls/{callId}',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'calls.accept',
    description: 'Accept call (RINGING -> ACTIVE)',
    phase: 'phase-b',
    method: 'POST',
    path: '/calls/{callId}/accept',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'calls.reject',
    description: 'Reject call',
    phase: 'phase-b',
    method: 'POST',
    path: '/calls/{callId}/reject',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'calls.hangup',
    description: 'Hang up call',
    phase: 'phase-b',
    method: 'POST',
    path: '/calls/{callId}/hangup',
    family: 'im',
    envelope: 'none'
  },
  {
    operation: 'calls.history',
    description: 'Call history (ended calls only)',
    phase: 'phase-b',
    method: 'GET',
    path: '/calls/history',
    family: 'im',
    envelope: 'none'
  }
]

const catalogByOp = new Map(OPERATION_CATALOG.map((item) => [item.operation, item]))

export function getOperationDefinition(operation: ApiOperation): OperationDefinition {
  const found = catalogByOp.get(operation)
  if (!found) {
    throw createAppError('unknown_operation', `Unknown operation ${operation}`)
  }
  return found
}

export function isApiOperation(value: unknown): value is ApiOperation {
  return typeof value === 'string' && (API_OPERATIONS as readonly string[]).includes(value)
}

export function unsupportedOperationError(operation: string): AppError {
  return createAppError(
    'unsupported',
    `Operation "${operation}" is not implemented`,
    { operation, retryable: false }
  )
}

export type InvokePayload = {
  operation: ApiOperation
  input: ApiInputMap[ApiOperation]
}

export type InvokeResult<K extends ApiOperation = ApiOperation> =
  | { ok: true; data: ApiOutputMap[K] }
  | { ok: false; error: AppError }
