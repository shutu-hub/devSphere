export type MomentVisibility = 'friends' | 'private' | 'selected' | 'excluded';
export type MomentMediaKind = 'image' | 'video';

export type MomentMediaView = {
  file_id: string;
  kind: MomentMediaKind;
  position: number;
};

export type MomentLikePreviewView = {
  user_id: string;
  created_at: string;
};

export type CommentView = {
  id: string;
  moment_id: string;
  author_id: string;
  content: string;
  root_comment_id: string | null;
  reply_to_comment_id: string | null;
  reply_to_user_id: string | null;
  created_at: string;
};

export type MomentView = {
  id: string;
  author_id: string;
  content: string;
  visibility: MomentVisibility;
  media: MomentMediaView[];
  like_count: number;
  comment_count: number;
  viewer_liked: boolean;
  likes_preview: MomentLikePreviewView[];
  comments_preview: CommentView[];
  created_at: string;
  updated_at: string;
};

export type MomentsFeedPage = {
  viewer_cover_file_id: string | null;
  items: MomentView[];
  next_cursor: string | null;
  has_more: boolean;
};

export type UserMomentsPage = {
  user_id: string;
  cover_file_id: string | null;
  items: MomentView[];
  next_cursor: string | null;
  has_more: boolean;
};

export type MomentLikeView = {
  moment_id: string;
  liked: boolean;
  like_count: number;
};

export type MomentLikesPage = {
  items: MomentLikePreviewView[];
  next_cursor: string | null;
  has_more: boolean;
};

export type CommentThreadView = {
  comment: CommentView;
  reply_count: number;
  latest_replies: CommentView[];
};

export type CommentThreadPage = {
  items: CommentThreadView[];
  next_cursor: string | null;
  has_more: boolean;
};

export type CommentPage = {
  items: CommentView[];
  next_cursor: string | null;
  has_more: boolean;
};

export type PrivacyView = {
  target_user_id: string;
  hide_their_moments: boolean;
  hide_my_moments: boolean;
};

export type CoverView = {
  file_id: string;
};

export type CreateMomentMediaInput = {
  file_id: string;
  kind: MomentMediaKind;
};

export type CreateMomentInput = {
  client_moment_id: string;
  content: string;
  media: CreateMomentMediaInput[];
  visibility: MomentVisibility;
  target_user_ids?: string[];
};

// The public file-grant route is called only by Electron Main (files-runtime)
// after a narrow context validation; these shapes exist for shared validation
// and tests and must never be wired into the renderer chat.request bridge.
export type MomentFileGrantContext =
  | { kind: 'moment'; moment_id: string }
  | { kind: 'moment_cover'; user_id: string };

export type MomentFileGrantRequest = {
  items: Array<{ file_id: string; context: MomentFileGrantContext }>;
};

export type MomentGrantView = {
  file_id: string;
  grant: string;
  expires_at: string;
};

export type MomentGrantResponse = {
  grants: MomentGrantView[];
};

export type MomentsPageOptions = {
  cursor?: string;
  limit?: number;
};
