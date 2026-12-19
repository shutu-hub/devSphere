use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use syncwave_platform::id::SnowflakeId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Friends,
    Private,
    Selected,
    Excluded,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Friends => "friends",
            Self::Private => "private",
            Self::Selected => "selected",
            Self::Excluded => "excluded",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "friends" => Some(Self::Friends),
            "private" => Some(Self::Private),
            "selected" => Some(Self::Selected),
            "excluded" => Some(Self::Excluded),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaInput {
    pub file_id: SnowflakeId,
    pub kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateMomentRequest {
    pub client_moment_id: String,
    pub content: String,
    pub media: Vec<MediaInput>,
    pub visibility: Visibility,
    #[serde(default)]
    pub target_user_ids: Option<Vec<SnowflakeId>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateCommentRequest {
    pub content: String,
    #[serde(default)]
    pub reply_to_comment_id: Option<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyRequest {
    pub hide_their_moments: bool,
    pub hide_my_moments: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverRequest {
    pub file_id: SnowflakeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileGrantsInput {
    pub items: Vec<FileGrantItemInput>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileGrantItemInput {
    pub file_id: SnowflakeId,
    pub context: FileGrantContext,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileGrantContext {
    pub kind: String,
    #[serde(default)]
    pub moment_id: Option<SnowflakeId>,
    #[serde(default)]
    pub user_id: Option<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageQuery {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct MediaView {
    pub file_id: SnowflakeId,
    pub kind: String,
    pub position: i16,
}

#[derive(Debug, Serialize)]
pub struct LikeView {
    pub user_id: SnowflakeId,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct CommentView {
    pub id: SnowflakeId,
    pub moment_id: SnowflakeId,
    pub author_id: SnowflakeId,
    pub content: String,
    pub root_comment_id: Option<SnowflakeId>,
    pub reply_to_comment_id: Option<SnowflakeId>,
    pub reply_to_user_id: Option<SnowflakeId>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct CommentThreadView {
    pub comment: CommentView,
    pub reply_count: i64,
    pub latest_replies: Vec<CommentView>,
}

#[derive(Debug, Serialize)]
pub struct MomentView {
    pub id: SnowflakeId,
    pub author_id: SnowflakeId,
    pub content: String,
    pub visibility: String,
    pub media: Vec<MediaView>,
    pub like_count: i64,
    pub comment_count: i64,
    pub viewer_liked: bool,
    pub likes_preview: Vec<LikeView>,
    pub comments_preview: Vec<CommentView>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct FeedResponse {
    pub viewer_cover_file_id: Option<SnowflakeId>,
    pub items: Vec<MomentView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct UserMomentsResponse {
    pub user_id: SnowflakeId,
    pub cover_file_id: Option<SnowflakeId>,
    pub items: Vec<MomentView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct LikeResult {
    pub moment_id: SnowflakeId,
    pub liked: bool,
    pub like_count: i64,
}

#[derive(Debug, Serialize)]
pub struct LikesPage {
    pub items: Vec<LikeView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct CommentsPage {
    pub items: Vec<CommentThreadView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct RepliesPage {
    pub items: Vec<CommentView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct PrivacyView {
    pub target_user_id: SnowflakeId,
    pub hide_their_moments: bool,
    pub hide_my_moments: bool,
}

#[derive(Debug, Serialize)]
pub struct CoverView {
    pub file_id: SnowflakeId,
}

#[derive(Debug, Serialize)]
pub struct FileGrantsResponse {
    pub grants: Vec<crate::files::IssuedFileGrant>,
}
