export type MessageView = {
  id: string;
  room_id: string;
  room_seq: number;
  sender_id: string;
  client_msg_id: string;
  content_type: string;
  content: string;
  version: number;
  recalled_at: string | null;
  recalled_by: string | null;
  created_at: string;
  updated_at: string;
};

export type MembershipView = {
  membership_epoch: number;
  role: string;
  join_seq: number;
  last_read_seq: number;
  muted_until: string | null;
  pinned: boolean;
  preferences_version: number;
};

export type RoomSummary = {
  id: string;
  type: string;
  name: string | null;
  created_by: string;
  last_seq: number;
  last_change_seq: number;
  acl_version: number;
  status: 'active' | 'disbanded';
  mute_all: boolean;
  profile_version: number;
  avatar_file_id: string | null;
  last_activity_at: string;
  created_at: string;
  membership: MembershipView;
  has_unread: boolean;
  last_message: MessageView | null;
};

export type RoomDetail = RoomSummary & { announcement: string; member_count: number };

export type RoomMemberView = {
  user_id: string;
  role: string;
  membership_epoch: number;
  join_seq: number;
  muted_until: string | null;
  joined_at: string;
};

export type UserProfile = {
  id: string;
  username: string;
  display_name: string;
  bio: string;
  avatar_url: string | null;
  created_at: string;
  updated_at: string;
};

export type RoomMemberPage = {
  items: RoomMemberView[];
  has_more: boolean;
  next_cursor: string | null;
  acl_version: number;
};

export type MessagePage = {
  items: MessageView[];
  has_more: boolean;
  next_before_seq: number | null;
  next_after_seq: number | null;
  change_token: string;
};

export type AfterChangePage = {
  items: MessageView[];
  has_more: boolean;
  next: string;
};

export type SyncControlEvent = {
  control_seq: number;
  room_id: string;
  event_type: string;
  membership_epoch: number;
  acl_version: number;
  occurred_at: string;
};

export type ContactView = {
  user_id: string;
  remark: string | null;
  created_at: string;
};

export type FriendRequestStatus = 'pending' | 'accepted' | 'rejected' | 'cancelled';

export type FriendRequestView = {
  id: string;
  requester_id: string;
  target_id: string;
  message: string;
  status: FriendRequestStatus;
  created_at: string;
  resolved_at: string | null;
};

export type SyncFriendRequestView = {
  id: string;
  requester_id: string;
  target_id: string;
  message: string;
  status: 'pending';
  created_at: string;
};

export type UserBlockView = {
  user_id: string;
  created_at: string;
};

export type SyncCollectionPage<T> = {
  items: T[];
  has_more: boolean;
};

export type StickerFavoriteView = {
  file_id: string;
  saved_at: string;
};

export type SyncResponse = {
  token: string;
  control: SyncCollectionPage<SyncControlEvent>;
  rooms: SyncCollectionPage<RoomSummary>;
  contacts: SyncCollectionPage<ContactView>;
  friend_requests: SyncCollectionPage<SyncFriendRequestView>;
  blocks: SyncCollectionPage<UserBlockView>;
  sticker_favorites: SyncCollectionPage<StickerFavoriteView>;
};

export type StickerFavoriteResult = {
  file_id: string;
  saved_at: string;
};

export type MessageAcceptedAck = {
  message_id: string;
  room_id: string;
  client_msg_id: string;
  created_at: string;
};

export type MessageSendStatus = {
  room_id: string;
  client_msg_id: string;
  server_time: string;
} & (
  | { state: 'not_found'; message_id: null; room_seq: null; message_version: null; failure_code: null }
  | { state: 'accepted'; message_id: string; room_seq: null; message_version: null; failure_code: null }
  | { state: 'persisted'; message_id: string; room_seq: number; message_version: number; failure_code: null }
  | { state: 'failed'; message_id: string; room_seq: null; message_version: null; failure_code: string }
);

export type MessagesBySeq = { messages: MessageView[]; omitted_seqs: number[] };

export type ReadResponse = { room_id: string; last_read_seq: number };

export type RoomPinView = {
  room_id: string;
  membership_epoch: number;
  pinned: boolean;
  preferences_version: number;
};

export type CreateRoomInput = {
  type: 'direct' | 'group';
  name?: string;
  member_ids: string[];
};

export type ContactRequestOutcome = 'pending' | 'accepted' | 'already_friends';

export type ContactRequestCreateResult = {
  outcome: ContactRequestOutcome;
  request: FriendRequestView | null;
};

export type ContactRequestAcceptResult = {
  request: FriendRequestView;
  friendship_created: boolean;
};

export type ContactRequestActionResult = { request: FriendRequestView };

export type ContactRemarkResult = {
  user_id: string;
  remark: string | null;
};

export type ContactBatchRemarkOutcome = 'updated' | 'unchanged' | 'error';

export type ContactBatchRemarkRow = {
  user_id: string;
  outcome: ContactBatchRemarkOutcome;
  code: string | null;
};

export type ContactBatchRemarkResult = {
  results: ContactBatchRemarkRow[];
};
