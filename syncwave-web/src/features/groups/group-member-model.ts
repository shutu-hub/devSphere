export type GroupViewerRole = 'owner' | 'admin' | 'member';

export type GroupMemberActionId = 'mute' | 'role' | 'transfer' | 'remove' | 'exit';

export function groupMemberActionIds(
  viewerRole: GroupViewerRole,
  self: boolean,
  targetRole: GroupViewerRole,
  active: boolean,
): GroupMemberActionId[] {
  if (!active) return [];
  if (self) return viewerRole === 'owner' ? [] : ['exit'];
  if (viewerRole === 'owner' && targetRole !== 'owner') return ['mute', 'role', 'transfer', 'remove'];
  if (viewerRole === 'admin' && targetRole === 'member') return ['mute', 'remove'];
  return [];
}

export function canRemoveGroupMember(
  viewerRole: GroupViewerRole,
  self: boolean,
  targetRole: GroupViewerRole,
  active: boolean,
): boolean {
  return groupMemberActionIds(viewerRole, self, targetRole, active).includes('remove');
}
