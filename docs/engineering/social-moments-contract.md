# Social Moments 详细契约

日期：2026-12-18；状态：**规划冻结前草案**；关联变更：`openspec/changes/social-moments/`。本文件是朋友圈（Moments）的详细接口、数据、SQL、权限和跨服务契约；未在本文冻结的字段不得在实现时自行扩张。实现只做一个当前版本，不保留旧客户端、旧协议、旧数据或旧版本兼容分支。

## 1. 服务边界

| 服务 | 拥有的数据/职责 | 本变更新增 |
|---|---|---|
| Social | 动态、动态媒体引用、动态可见对象、好友级朋友圈隐私、点赞、评论、封面、Social Outbox | 独立 `syncwave_social` 数据库、`social-server`、`social-migrate`、`social-outbox` |
| Identity | 用户、会话、认证 | Social 服务 caller token；允许 Social 调用会话验证 |
| Collaboration | 好友、拉黑、群、房间、消息 | 只读内部好友快照/好友状态查询，仅允许 Social caller |
| Files | 文件元数据、对象存储、引用生命周期、读取 grant | `moment` 上传用途；`moment`/`moment_cover` 引用；Social issuer/purpose；引用校验路由 |
| Notifications | 通知记录与发送 | 本变更不修改；朋友圈互动通知不实现、不伪造 |
| Realtime | WebSocket、连接租约、路由 | 本变更不修改；不新增朋友圈 WS 帧 |

硬约束：

- Social 不得直接连接 Identity/Collaboration/Files 数据库；不得在事务内发起 HTTP、NATS 或对象存储调用。
- 好友事实只由 Collaboration 维护；Social 通过 Collaboration 的受权内部 API 读取，失败时 fail-closed，不得把空好友集当作“没有权限问题”的成功结果。
- 文件字节只在 Files/MinIO；Social 只存 `file_id` 和引用关系，不代理文件内容。
- 通知、推送、统一 `/v1/sync`、WebSocket 不在本变更中实现第二套实现；本变更不写通用同步/通知引擎。

## 2. 通用约定

- 外部 API 前缀：`/v1/moments`；默认监听 `127.0.0.1:17006`（`SYNCWAVE_BIND` 可覆盖）。
- 认证：`Authorization: Bearer <access token>`；Social 每次调用 Identity `POST /internal/v1/auth/sessions/verify` 验证，不缓存会话；普通 access token 不可伪造服务身份。
- 请求体：JSON，`Content-Type: application/json`，上限 64 KiB；拒绝未知字段、重复 JSON key 和非法类型。
- 业务 ID：正 Snowflake ID 的十进制字符串；服务端使用 `IdNamespace::Social` 生成 Social 实体/事件 ID；对外不使用 UUID。
- 时间：RFC3339 UTC；排序以数据库时间加 ID 作为稳定次序。
- 翻页：`cursor` 为不透明签名游标，绑定调用者、用途和相关对象；`limit` 有上下界，默认值见各接口；非法/篡改游标返回 400 `invalid_cursor`。游标格式为 `m1.<base64url(payload)>.<base64url(hmac-sha256)>`，payload 至少包含 `v=1`、`scope`、`viewer_id`、`subject_id`、`after_at`、`after_id`，HMAC 密钥为 `SYNCWAVE_SOCIAL_CURSOR_SECRET`，不同服务/用途密钥不得复用。
- 错误信封：`{"error":{"code","message","request_id"}}`。稳定错误码：
  - 400：`invalid_request`、`invalid_cursor`、`invalid_audience`
  - 401：`unauthorized`
  - 403：`forbidden`、`friendship_required`
  - 404：`moment_not_found`、`comment_not_found`、`profile_not_found`
  - 409：`moment_conflict`（幂等键相同、请求指纹不同）
  - 410：`moment_deleted`（幂等键对应动态已删除，不能再以此键创建）
  - 400：`file_unavailable`（Files 拒绝媒体文件）
  - 503：`dependency_unavailable`（Identity/Collaboration/Files/NATS/数据库依赖失败）
  - 413/415 等由统一 body/媒体限制映射，不泄露内部错误。
- 依赖调用失败一律是 503 `dependency_unavailable`，不得返回空列表/假成功。
- 所有读取和交互在服务端重新校验权限；不可见/已删除的动态统一按不存在处理（404），不泄露其是否曾存在。
- 动态发布后不可编辑。只允许作者删除；删除是软删除并触发媒体引用释放。第一版不实现编辑、审核、恢复、版本对比。

## 3. 数据模型与 DDL

### 3.1 Social 数据库 `syncwave_social`

迁移只前向、无外键、无 UUID、无触发器；迁移角色 `syncwave_social_migrator` 拥有 schema/迁移权限，运行角色 `syncwave_social_runtime` 只获以下表的 DML 权限，不能 DDL、建角色、跨库。

```sql
-- 0001_social_moments_init.sql
CREATE TABLE moments (
    id                bigint PRIMARY KEY,
    author_id         bigint NOT NULL,
    client_moment_id  text NOT NULL,
    request_hash      bytea NOT NULL,
    content           text NOT NULL DEFAULT '',
    visibility        text NOT NULL,
    like_count        bigint NOT NULL DEFAULT 0,
    comment_count     bigint NOT NULL DEFAULT 0,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    deleted_at        timestamptz,
    CONSTRAINT moments_author_positive CHECK (author_id > 0),
    CONSTRAINT moments_client_id_shape CHECK (client_moment_id ~ '^[A-Za-z0-9_.:-]{1,64}$'),
    CONSTRAINT moments_request_hash_len CHECK (octet_length(request_hash) = 32),
    CONSTRAINT moments_content_len CHECK (char_length(content) <= 2000),
    CONSTRAINT moments_visibility_valid CHECK (visibility IN ('friends','private','selected','excluded')),
    CONSTRAINT moments_counts_nonnegative CHECK (like_count >= 0 AND comment_count >= 0),
    CONSTRAINT moments_deleted_after_created CHECK (deleted_at IS NULL OR deleted_at >= created_at),
    CONSTRAINT moments_author_client_unique UNIQUE (author_id, client_moment_id)
);
CREATE INDEX moments_author_timeline_idx
    ON moments (author_id, created_at DESC, id DESC) WHERE deleted_at IS NULL;

CREATE TABLE moment_media (
    moment_id  bigint NOT NULL,
    position   smallint NOT NULL,
    file_id    bigint NOT NULL,
    kind       text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (moment_id, position),
    CONSTRAINT moment_media_position_range CHECK (position BETWEEN 0 AND 8),
    CONSTRAINT moment_media_positive CHECK (moment_id > 0 AND file_id > 0),
    CONSTRAINT moment_media_kind_valid CHECK (kind IN ('image','video')),
    CONSTRAINT moment_media_file_unique UNIQUE (moment_id, file_id)
);

CREATE TABLE moment_targets (
    moment_id      bigint NOT NULL,
    target_user_id bigint NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (moment_id, target_user_id),
    CONSTRAINT moment_targets_positive CHECK (moment_id > 0 AND target_user_id > 0)
);

CREATE TABLE moment_privacy (
    owner_id              bigint NOT NULL,
    target_id             bigint NOT NULL,
    hide_their_moments    boolean NOT NULL DEFAULT false,
    hide_my_moments       boolean NOT NULL DEFAULT false,
    updated_at            timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, target_id),
    CONSTRAINT moment_privacy_positive CHECK (owner_id > 0 AND target_id > 0),
    CONSTRAINT moment_privacy_distinct CHECK (owner_id <> target_id),
    CONSTRAINT moment_privacy_not_all_false CHECK (hide_their_moments OR hide_my_moments)
);

CREATE TABLE moment_likes (
    moment_id  bigint NOT NULL,
    user_id    bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (moment_id, user_id),
    CONSTRAINT moment_likes_positive CHECK (moment_id > 0 AND user_id > 0)
);
CREATE INDEX moment_likes_moment_timeline_idx
    ON moment_likes (moment_id, created_at DESC, user_id DESC);

CREATE TABLE moment_comments (
    id                 bigint PRIMARY KEY,
    moment_id          bigint NOT NULL,
    author_id          bigint NOT NULL,
    root_comment_id    bigint,
    reply_to_comment_id bigint,
    reply_to_user_id   bigint,
    content            text NOT NULL,
    created_at         timestamptz NOT NULL DEFAULT now(),
    deleted_at         timestamptz,
    CONSTRAINT moment_comments_ids_positive CHECK (
        moment_id > 0 AND author_id > 0
        AND (root_comment_id IS NULL OR root_comment_id > 0)
        AND (reply_to_comment_id IS NULL OR reply_to_comment_id > 0)
        AND (reply_to_user_id IS NULL OR reply_to_user_id > 0)
    ),
    CONSTRAINT moment_comments_content_len CHECK (char_length(content) BETWEEN 1 AND 500),
    CONSTRAINT moment_comments_thread_shape CHECK (
        (root_comment_id IS NULL AND reply_to_comment_id IS NULL AND reply_to_user_id IS NULL)
        OR (
            root_comment_id IS NOT NULL AND reply_to_comment_id IS NOT NULL
            AND reply_to_user_id IS NOT NULL
            AND root_comment_id <> id AND reply_to_comment_id <> id
        )
    ),
    CONSTRAINT moment_comments_deleted_after_created CHECK (deleted_at IS NULL OR deleted_at >= created_at)
);
CREATE INDEX moment_comments_roots_idx
    ON moment_comments (moment_id, created_at ASC, id ASC)
    WHERE root_comment_id IS NULL AND deleted_at IS NULL;
CREATE INDEX moment_comments_replies_idx
    ON moment_comments (root_comment_id, created_at ASC, id ASC)
    WHERE root_comment_id IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX moment_comments_recent_idx
    ON moment_comments (moment_id, created_at DESC, id DESC)
    WHERE deleted_at IS NULL;

CREATE TABLE moment_covers (
    user_id    bigint PRIMARY KEY,
    file_id    bigint,
    revision   bigint NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT moment_covers_user_positive CHECK (user_id > 0),
    CONSTRAINT moment_covers_file_positive CHECK (file_id IS NULL OR file_id > 0),
    CONSTRAINT moment_covers_revision_positive CHECK (revision > 0)
);

CREATE TABLE outbox_events (
    id                bigint PRIMARY KEY,
    event_type        text NOT NULL,
    schema_version    integer NOT NULL DEFAULT 2,
    aggregate_type    text NOT NULL,
    aggregate_id      bigint NOT NULL,
    aggregate_version bigint NOT NULL,
    trace_id          text NOT NULL,
    payload           jsonb NOT NULL,
    status            text NOT NULL DEFAULT 'pending',
    attempts          integer NOT NULL DEFAULT 0,
    available_at      timestamptz NOT NULL DEFAULT now(),
    claimed_by        text,
    claim_generation  bigint NOT NULL DEFAULT 0,
    claim_expires_at  timestamptz,
    last_error        text,
    published_at      timestamptz,
    failed_at         timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT outbox_event_type_len CHECK (char_length(event_type) BETWEEN 1 AND 64),
    CONSTRAINT outbox_schema_version_positive CHECK (schema_version > 0),
    CONSTRAINT outbox_aggregate_type_valid CHECK (aggregate_type IN ('moment','user')),
    CONSTRAINT outbox_aggregate_version_positive CHECK (aggregate_version > 0),
    CONSTRAINT outbox_trace_id_len CHECK (char_length(trace_id) BETWEEN 1 AND 64),
    CONSTRAINT outbox_status_valid CHECK (status IN ('pending','published','failed')),
    CONSTRAINT outbox_attempts_nonnegative CHECK (attempts >= 0),
    CONSTRAINT outbox_claim_generation_nonnegative CHECK (claim_generation >= 0),
    CONSTRAINT outbox_published_at_required CHECK (status <> 'published' OR published_at IS NOT NULL),
    CONSTRAINT outbox_failed_at_required CHECK (status <> 'failed' OR failed_at IS NOT NULL),
    CONSTRAINT outbox_event_type_valid CHECK (event_type IN ('file.reference.confirmed','file.reference.released'))
);
CREATE INDEX outbox_social_pending_idx
    ON outbox_events (available_at, id) WHERE status = 'pending';
CREATE INDEX outbox_social_aggregate_idx
    ON outbox_events (aggregate_id, event_type);

GRANT SELECT, INSERT, UPDATE, DELETE ON
    moments, moment_media, moment_targets, moment_privacy,
    moment_likes, moment_comments, moment_covers, outbox_events
    TO syncwave_social_runtime;
```

### 3.2 Files 数据库迁移（文件服务 owner）

Files 新增迁移 `0002_moment_purposes.sql`：

- `files_purpose_valid` 扩展为允许 `moment`；
- `file_references_type_valid` 扩展为允许 `moment`、`moment_cover`；
- `file_references_scope_rule`：`message`/`room_avatar` 必须有 scope，`sticker_favorite`/`moment`/`moment_cover` 的 scope 必须为空；
- runtime DML 权限不变；迁移不改变既有 `files`/`file_references` 行数据，不新建表。

Files 语义扩展：

| 项目 | 规则 |
|---|---|
| 上传用途 `moment` | 认证用户上传；图片（PNG/JPEG/GIF/WebP）重新编码去除元数据；视频仅接受 MP4/WebM；单文件 ≤25 MiB；不接受活动内容；图片/视频的安全判定由 Files 负责 |
| 引用类型 `moment` | `ref_id = moment_id`，`scope_id = NULL`，`ref_version = 1`；媒体使用 `use = image|video`，`use_basis = owner`；每条动态媒体按 ≤8 个文件分块预留/确认/释放 |
| 引用类型 `moment_cover` | `ref_id = user_id`，`scope_id = NULL`，`ref_version = cover_revision`；`use = moment_cover`，`use_basis = owner`；单文件 `file_id` |
| 读取 grant | 新增 purpose `moment`；issuer 必须为 `social`（其他既有 purpose 仍只接受 `collaboration`）；grant 绑定 `sub`(用户)/`sid`(会话)/`fid`(文件)/TTL 30 秒；Files 不回调 Social |
| 引用校验 | Files Worker 对 `moment`/`moment_cover` 调用 Social `POST /internal/v1/file-references/verify`；对既有类型继续调用 Collaboration；未确认引用继续由现有 GC 处理 |

### 3.3 其他服务无数据模型变化

- Identity：只增加 caller/token 和会话验证许可，无迁移。
- Collaboration：只增加只读内部好友查询，无迁移；好友事实仍在其现有表。
- Notifications/Realtime：无迁移、无表、无协议变化。

## 4. 功能与可见性规则

### 4.1 动态

- 作者发布后内容、媒体顺序和可见性不可变；动态可删除（软删除）。
- `visibility`：
  - `friends`：仅当前好友可见（不是公开互联网）；
  - `private`：仅作者可见；
  - `selected`：仅作者 + `moment_targets` 中列出的、当前仍是好友的用户可见；
  - `excluded`：当前好友中除 `moment_targets` 列出的用户外可见。
- 发布时 `selected`/`excluded` 的目标必须是当前好友、非本人、1..1000 个、无重复；否则整次请求 400 `invalid_audience`，不创建动态。
- 作者始终可见自己的动态（包括 `private`）；非作者永远看不到 `private`。
- 关系/隐私变化在读取时重新判断：解除好友、拉黑、`moment_privacy` 设置变化后，旧内容不再对无权用户可见；不要求删除历史交互行。
- `moment_privacy` 命中任一方向都不可见：
  - 作者对查看者设置 `hide_my_moments=true`；
  - 查看者对作者设置 `hide_their_moments=true`；
  - 作者和查看者不再是好友，或 Collaboration 判定存在拉黑。
- 好友关系/隐私查询失败 → 503 `dependency_unavailable`；不得返回空 Feed/空详情。
- 仅作者可删除动态；删除后重复删除按 204 幂等处理（作者）；非作者读到已删除按 404。

### 4.2 媒体

- 一条动态媒体：0..9 张图片，或有且仅有 1 个视频；图片与视频不得混合；允许纯文本动态。
- 每个媒体条目由客户端声明 `kind=image|video` 和 `file_id`；Files 预留时验证文件 purpose 为 `moment`、ready、归作者所有、类型安全、数量/类型符合；不通过返回 400 `file_unavailable`，不创建动态。
- 动态写入前先调用 Files 预留（每批最多 8 个，超出分块），**不在数据库事务中做外部调用**；预留后本地事务失败或请求取消时，未确认引用由 Files 现有 GC 宽限清理；不把孤立引用写成成功引用。
- 本地事务提交时写 `file.reference.confirmed` Outbox（每批 ≤8 个文件）；删除动态/清除封面时写 `file.reference.released` Outbox；Outbox Worker 等待 JetStream ack 后才标记 published，失败有界重试/失败记录/DLQ 语义沿用现有 Outbox 规范。
- 读取：客户端调用 `POST /v1/moments/file-grants` 获取 30 秒 grant，再由 Electron Main 调用 Files 读取；Social 在签发 grant 时校验动态可见性/媒体归属/封面可见性；不可见或不属于该上下文的 item 不签发 grant（响应省略），不泄露存在性。

### 4.3 点赞与评论

- 每用户对每条动态至多一个赞：唯一键 `(moment_id,user_id)`；PUT 幂等；DELETE 幂等；`like_count` 与点赞表在同一本地事务维护，不出现负数。
- 评论两级：一级评论（`root_comment_id IS NULL`）和回复（`root_comment_id` 指向一级评论）；回复可带 `reply_to_comment_id` 指向同一动态下的任意非删除评论，`reply_to_user_id` 由服务端根据目标评论作者写入，客户端不能伪造。
- 评论/回复必须先通过动态当前可见性；对不可见动态返回 404 `moment_not_found`。
- 评论作者或动态作者可删除评论；一级评论删除时同事务软删除其全部未删除回复并扣减 `comment_count`；回复删除只扣减一条。重复删除/不存在返回 404 `comment_not_found`。
- 评论、点赞不改变动态 `created_at` 或 Feed 排序；动态 `like_count`/`comment_count` 与列表页一致（同一事务维护）。

### 4.4 好友级隐私

- 隐私项由当前用户（owner）为自己设置，方向明确：
  - `hide_their_moments`：owner 不查看 target 的朋友圈；
  - `hide_my_moments`：target 不查看 owner 的朋友圈。
- 仅当前好友可读取/写入该设置（先通过 Collaboration 校验）；非好友返回 403 `friendship_required`；不存在的 target 同样不泄露。
- `GET` 无记录时返回两个 `false`；`PUT` 两个字段必须同时提供，`true`/`false` 任意组合；全 `false` 删除记录。幂等。
- 好友删除/拉黑后动态访问本身即被好友门禁/拉黑语义拒绝；隐私记录保留，重新成为好友后仍生效，直到用户修改（这是本期冻结行为）。
- 封面可见性与动态可见性一致受好友关系及两向隐私标志限制。

### 4.5 封面

- 用户可设置/清除自己的朋友圈封面；最多一张图片，文件必须是本人上传的 `moment` purpose 图片；Files 拒绝视频/非本人文件。
- `PUT /v1/moments/cover` 先预留 `moment_cover` 引用（`ref_id=user_id`、`ref_version=新 revision`、scope 为空），再本地事务更新 `moment_covers`（`file_id`、`revision`、`updated_at`）并写确认/释放 Outbox；不把外部调用放入事务。
- 清除封面只允许本人；无封面时 204 幂等；旧文件引用通过释放事件回收。
- 封面文件经过 `POST /v1/moments/file-grants` 的 `moment_cover` 上下文签发 grant；`GET /v1/moments/users/{id}` 与 `GET /v1/moments/feed` 返回已授权可见的 `cover_file_id`（否则 null）。

## 5. 外部 HTTP 接口

以下所有接口都要求有效 access token；除另行说明外，权限失败/不可见资源返回上节稳定错误码。

### 5.1 发布动态

`POST /v1/moments`

请求体（严格字段，`target_user_ids` 可省略）：

```json
{
  "client_moment_id": "c-20261218-0001",
  "content": "周末爬山",
  "media": [
    {"file_id": "123456789012345678", "kind": "image"}
  ],
  "visibility": "selected",
  "target_user_ids": ["222", "333"]
}
```

输入规则：

- `client_moment_id`：字符串 1..64，匹配 `^[A-Za-z0-9_.:-]{1,64}$`；
- `content`：0..2000 个 Unicode 字符（服务端按 `char_length`）；`content` 与 `media` 不能同时为空；
- `media`：数组 0..9；元素严格 `{file_id, kind}`；`kind=image|video`；有视频时只能 1 个且不能有图片；
- `visibility`：`friends|private|selected|excluded`；
- `target_user_ids`：`selected`/`excluded` 时必填 1..1000 个唯一好友 ID，不能含本人；`friends`/`private` 时必须省略或空数组。

幂等与事务：

- 幂等键 `(author_id, client_moment_id)`；请求指纹为以下字段的 SHA-256：`content`、按顺序的 `(file_id,kind)`、`visibility`、排序后的 `target_user_ids`（长度前缀编码；不包含 `client_moment_id`/作者）。相同键 + 相同指纹且存在未删除动态 → 200 返回原动态；相同键 + 不同指纹 → 409 `moment_conflict`；相同键对应已删除动态 → 410 `moment_deleted`；不重建、不复活。
- 新建：先在事务外完成好友目标校验（Collaboration `friend-status`）与 Files 预留（媒体每批 ≤8；无媒体则跳过）；再开启 PostgreSQL 事务插入动态、媒体、目标、确认 Outbox；提交后返回 201。唯一键并发冲突时查询现有行按上述规则返回/冲突，失败请求的未确认 Files 引用由 GC 清理。
- 不修改任何已存在动态；无编辑接口。
- 响应 201/200：`MomentView`（`likes_preview=[]`、`comments_preview=[]`；其余字段见 §5.2）。

### 5.2 视图对象

```json
{
  "id": "100000000000000001",
  "author_id": "200",
  "content": "周末爬山",
  "visibility": "friends",
  "media": [
    {"file_id": "300", "kind": "image", "position": 0}
  ],
  "like_count": 2,
  "comment_count": 1,
  "viewer_liked": true,
  "likes_preview": [
    {"user_id": "201", "created_at": "2026-12-18T08:00:00Z"}
  ],
  "comments_preview": [
    {
      "id": "400",
      "moment_id": "100000000000000001",
      "author_id": "202",
      "content": "风景不错",
      "root_comment_id": null,
      "reply_to_comment_id": null,
      "reply_to_user_id": null,
      "created_at": "2026-12-18T08:01:00Z"
    }
  ],
  "created_at": "2026-12-18T07:59:00Z",
  "updated_at": "2026-12-18T07:59:00Z"
}
```

- `likes_preview`：该页每条动态最多 10 个最近点赞，按 `created_at DESC,user_id DESC`；
- `comments_preview`：该页每条动态最多 5 个最近未删除评论（一级和回复合并），取最近 5 个后按创建时间升序返回；
- 用户展示资料不在 Social 持久化；客户端用 Identity 批量/资料接口解析 `author_id`/`user_id`，并遵守其缓存策略；
- `visibility` 在返回中保留当前值；不返回 `moment_targets` 明细（作者/查看者的受众列表不通过视图泄漏）。

### 5.3 Feed

`GET /v1/moments/feed?limit=20&cursor=<opaque>`

- `limit`：1..50，默认 20；`cursor` 可选；游标绑定当前用户和 `scope=feed`。
- 先通过 Collaboration `friend-snapshot` 得到当前好友 ID 集合（失败 503）；把本人加入候选作者集；查询本人 + 当前好友中可见的动态；排序 `created_at DESC, id DESC`；`limit+1` 判断 `has_more`。
- 响应：

```json
{
  "viewer_cover_file_id": "900",
  "items": [
    {
      "id": "100000000000000001",
      "author_id": "200",
      "content": "周末爬山",
      "visibility": "friends",
      "media": [],
      "like_count": 0,
      "comment_count": 0,
      "viewer_liked": false,
      "likes_preview": [],
      "comments_preview": [],
      "created_at": "2026-12-18T07:59:00Z",
      "updated_at": "2026-12-18T07:59:00Z"
    }
  ],
  "next_cursor": "m1....",
  "has_more": true
}
```

本人封面不存在时为 `null`。

### 5.4 指定用户朋友圈

`GET /v1/moments/users/{user_id}?limit=20&cursor=<opaque>`

- 本人：可查看全部自己的未删除动态（包括 `private/selected/excluded`），返回自己的封面；
- 其他用户：必须是当前好友、无两向隐私隐藏且无拉黑；否则 404 `profile_not_found`；返回该用户当前对查看者可见的动态和封面；
- 排序 `created_at DESC,id DESC`；`limit` 1..50 默认 20；
- 响应：`{ "user_id", "cover_file_id": string|null, "items": [MomentView], "next_cursor", "has_more" }`。

### 5.5 动态详情

`GET /v1/moments/{moment_id}`

- 404 `moment_not_found`（不存在、已删除、不可见）；
- 响应 `MomentView`（与 Feed 同样包含预览）。

### 5.6 删除动态

`DELETE /v1/moments/{moment_id}`

- 作者且未删除：事务锁动态、置 `deleted_at/updated_at`、写每批 ≤8 个 `file.reference.released` Outbox；204；
- 作者且已删除：204（幂等）；可见但非作者：403 `forbidden`；不可见/不存在：404 `moment_not_found`；
- 不删除点赞/评论行；其读取被动态软删除阻断；所有媒体引用释放；不触碰 Files 字节。

### 5.7 点赞

`PUT /v1/moments/{moment_id}/like`、`DELETE /v1/moments/{moment_id}/like`

- 200 响应：`{"moment_id":"...","liked":true|false,"like_count":2}`；
- 详见事务：锁动态行 → 校验本地可见性/未删除 → 插入或删除 `moment_likes` → 仅在状态实际变化时更新 `like_count` → 提交；
- 重复 PUT/DELETE 幂等；不可见/已删除 404；`like_count` 始终非负。

`GET /v1/moments/{moment_id}/likes?limit=50&cursor=<opaque>`

- `limit` 1..100 默认 50；排序 `created_at DESC,user_id DESC`；
- 响应 `{ "items":[{"user_id","created_at"}], "next_cursor": string|null, "has_more": bool }`；
- 可见性不足/已删除 404。

### 5.8 评论

`POST /v1/moments/{moment_id}/comments`

```json
{"content": "风景不错", "reply_to_comment_id": "400"}
```

- `content` 1..500 Unicode 字符；`reply_to_comment_id` 可省略；回复目标必须属于同一动态且未删除；
- 服务端计算 `root_comment_id`（目标为一级评论则等于目标 id，否则等于目标 `root_comment_id`）、`reply_to_user_id`（目标作者）；客户端不得传这些字段；
- 201 `CommentView`；动态不可见/已删除 404；目标评论不存在/已删除 404 `comment_not_found`。

`GET /v1/moments/{moment_id}/comments?limit=20&cursor=<opaque>`

- 只返回一级评论线程：`{"items":[CommentThreadView], "next_cursor", "has_more"}`；`limit` 1..50 默认 20；一级评论按 `created_at ASC,id ASC`；
- `CommentThreadView`：`{"comment": CommentView, "reply_count": int, "latest_replies": [CommentView]}`；`latest_replies` 取该根评论下最近 2 条未删除回复并按时间升序返回；`reply_count` 为未删除回复总数；
- 动态不可见/已删除 404。

`GET /v1/moments/{moment_id}/comments/{comment_id}/replies?limit=50&cursor=<opaque>`

- `comment_id` 必须是该动态的一级评论；否则 404 `comment_not_found`；`limit` 1..100 默认 50；回复按 `created_at ASC,id ASC`；
- 响应 `{"items":[CommentView], "next_cursor", "has_more"}`。

`DELETE /v1/moments/{moment_id}/comments/{comment_id}`

- 评论作者或动态作者可删除；可见但无权限 403 `forbidden`；不可见动态/评论 404；
- 删除一级评论时软删除其全部未删除回复；同一事务更新 `comment_count`（按受影响未删除行数扣减）；204；不存在/已删除 404 `comment_not_found`。

`CommentView`：

```json
{
  "id": "400",
  "moment_id": "100000000000000001",
  "author_id": "202",
  "content": "风景不错",
  "root_comment_id": null,
  "reply_to_comment_id": null,
  "reply_to_user_id": null,
  "created_at": "2026-12-18T08:01:00Z"
}
```

### 5.9 好友级隐私

`GET /v1/moments/privacy/{target_user_id}` → `PrivacyView`

`PUT /v1/moments/privacy/{target_user_id}`

```json
{"hide_their_moments": true, "hide_my_moments": false}
```

- 必须 current friend；否则 403 `friendship_required`；两个布尔字段必填、严格类型；返回 `{"target_user_id","hide_their_moments","hide_my_moments"}`；
- 幂等 upsert；全 false 删除记录；`hide_their_moments=true` 阻止 owner 查看 target 动态/封面；`hide_my_moments=true` 阻止 target 查看 owner 动态/封面；
- 设置不改变已有点赞/评论行，只影响当前及后续读取权限。

### 5.10 封面

`PUT /v1/moments/cover`

```json
{"file_id": "300"}
```

- 200 `{"file_id":"300"}`；文件必须为本人 `moment` purpose 图片；
- 先预留 Files `moment_cover` 引用，再本地事务更新 `moment_covers`、确认/释放 Outbox；并发请求按最终提交行状态生效；重复同文件也允许生成新 revision（结果文件不变）；
- `DELETE /v1/moments/cover`：204；无封面也 204；有封面时释放旧引用并置空；仅本人；
- 封面不在发布动态的媒体数量限制内。

### 5.11 文件授权

`POST /v1/moments/file-grants`

```json
{
  "items": [
    {"file_id": "300", "context": {"kind": "moment", "moment_id": "100000000000000001"}},
    {"file_id": "900", "context": {"kind": "moment_cover", "user_id": "200"}}
  ]
}
```

- items 1..50，file_id 唯一；context 严格字段，仅支持 `moment` 与 `moment_cover`；
- 对 `moment`：文件必须是该动态的媒体且查看者当前可见；对 `moment_cover`：文件必须是该用户当前封面且查看者可见其朋友圈/封面；
- 通过项返回 `{"file_id","grant","expires_at"}`；未通过项**默默省略**（不泄露存在性）；`grants` 最多 50 项；
- grant 固定 30 秒，claims 为 `iss="social"`、`aud="files"`、`sub=viewer`、`sid=session`、`fid=file_id`、`purpose="moment"`；使用 `SYNCWAVE_FILES_READ_GRANT_SECRET` 签名；每请求使用同一签发时间；不调用 Files；
- 响应：`{"grants":[{"file_id","grant","expires_at"}]}`。

## 6. 关键 SQL 与事务

以下 SQL 是契约级基准；实现可优化但不得改变结果、锁序和失败语义。

### 6.1 Feed / 用户动态候选查询（Feed）

```sql
SELECT m.id, m.author_id, m.client_moment_id, m.content, m.visibility,
       m.like_count, m.comment_count, m.created_at, m.updated_at
FROM moments m
WHERE m.deleted_at IS NULL
  AND m.author_id = ANY($2::bigint[])           -- 本人 + 当前好友；用户页则为目标用户
  AND (
    m.author_id = $1                             -- 本人始终可见
    OR (
      m.visibility IN ('friends','selected','excluded')
      AND NOT EXISTS (
        SELECT 1 FROM moment_privacy p
        WHERE (p.owner_id = $1 AND p.target_id = m.author_id AND p.hide_their_moments)
           OR (p.owner_id = m.author_id AND p.target_id = $1 AND p.hide_my_moments)
      )
      AND (
        m.visibility = 'friends'
        OR (m.visibility = 'selected' AND EXISTS (
              SELECT 1 FROM moment_targets t
              WHERE t.moment_id = m.id AND t.target_user_id = $1))
        OR (m.visibility = 'excluded' AND NOT EXISTS (
              SELECT 1 FROM moment_targets t
              WHERE t.moment_id = m.id AND t.target_user_id = $1))
      )
    )
  )
  AND ($3::timestamptz IS NULL OR (m.created_at, m.id) < ($3::timestamptz, $4::bigint))
ORDER BY m.created_at DESC, m.id DESC
LIMIT $5;
```

- `$1`=viewer_id，`$2`=作者候选集合，`$3/$4`=游标，`$5`=`limit+1`。
- 读取当前好友集合必须在查询前通过 Collaboration `friend-snapshot`；若查询目标用户页，目标好友/隐私检查在 API 层先完成，再以 `$2={target}` 查询同一可见性条件（本人分支除外）。
- 页面组装：按返回 moment ID 批量查 `moment_media`、`moment_likes`（viewer_liked 与 preview 窗口）、`moment_comments`（最近 5 条 preview）、`moment_covers`；不得执行 N+1 每动态查询。

### 6.2 预览字段

```sql
-- likes preview
SELECT moment_id, user_id, created_at
FROM (
  SELECT l.moment_id, l.user_id, l.created_at,
         row_number() OVER (
           PARTITION BY l.moment_id ORDER BY l.created_at DESC, l.user_id DESC
         ) AS rn
  FROM moment_likes l WHERE l.moment_id = ANY($1::bigint[])
) x WHERE rn <= 10;

-- comments preview（先取最近 5，再按时间升序展示）
SELECT * FROM (
  SELECT c.id, c.moment_id, c.author_id, c.content,
         c.root_comment_id, c.reply_to_comment_id, c.reply_to_user_id, c.created_at,
         row_number() OVER (
           PARTITION BY c.moment_id ORDER BY c.created_at DESC, c.id DESC
         ) AS rn
  FROM moment_comments c
  WHERE c.moment_id = ANY($1::bigint[]) AND c.deleted_at IS NULL
) x
WHERE rn <= 5;
```

（实现时对上述最近 5 行按 `created_at ASC,id ASC` 返回；不得截断错误。）

### 6.3 点赞事务

```sql
BEGIN;
SELECT id, author_id, visibility, deleted_at, like_count
FROM moments WHERE id = $1 FOR UPDATE;
-- 本地可见性/未删除校验；好友/隐私在事务外已通过 Collaboration 校验
INSERT INTO moment_likes (moment_id, user_id)
VALUES ($1, $2)
ON CONFLICT (moment_id, user_id) DO NOTHING
RETURNING user_id;
-- 仅插入成功时：
UPDATE moments SET like_count = like_count + 1, updated_at = now() WHERE id = $1;
SELECT like_count FROM moments WHERE id = $1;
COMMIT;
```

- 取消赞同理：`DELETE ... RETURNING`，仅实际删除行时 `like_count = GREATEST(like_count - 1, 0)`。
- 动态行锁是锁序第一项；代码不得先锁点赞/评论再锁动态。

### 6.4 评论事务

```sql
BEGIN;
SELECT id, author_id, visibility, deleted_at
FROM moments WHERE id = $1 FOR UPDATE;
-- 本地可见性/未删除校验

-- 回复时，读取目标评论并确认属于同一动态且 deleted_at IS NULL：
SELECT id, author_id, root_comment_id
FROM moment_comments
WHERE id = $2 AND moment_id = $1 AND deleted_at IS NULL;

INSERT INTO moment_comments (
  id, moment_id, author_id, root_comment_id,
  reply_to_comment_id, reply_to_user_id, content
) VALUES (
  $new_id, $1, $author, $root_id, $reply_to_id, $reply_to_user_id, $content
);
UPDATE moments SET comment_count = comment_count + 1, updated_at = now() WHERE id = $1;
COMMIT;
```

- 删除一级评论时先锁动态行，再 `UPDATE moment_comments SET deleted_at = now() WHERE (id = $comment_id OR root_comment_id = $comment_id) AND moment_id = $moment_id AND deleted_at IS NULL RETURNING id`，按返回行数扣减 `comment_count`；删除回复只扣减 1。不得出现负计数。
- 事务内不调用 Collaboration/Identity/Files。

### 6.5 隐私 upsert

```sql
INSERT INTO moment_privacy (owner_id, target_id, hide_their_moments, hide_my_moments, updated_at)
VALUES ($1, $2, $3, $4, now())
ON CONFLICT (owner_id, target_id) DO UPDATE
SET hide_their_moments = EXCLUDED.hide_their_moments,
    hide_my_moments = EXCLUDED.hide_my_moments,
    updated_at = now();
-- 两布尔均 false 时改写为 DELETE FROM moment_privacy WHERE owner_id=$1 AND target_id=$2;
```

### 6.6 封面与媒体引用

- 封面 `PUT`：预生成 Snowflake `revision` 并调用 Files reserve（`ref_type='moment_cover'`, `ref_id=user_id`, `scope_id=NULL`, `ref_version=revision`, `use='moment_cover'`, `use_basis='owner'`）；事务锁 `moment_covers`（不存在则插入）并更新 `file_id/revision`，写确认新引用 + 释放旧引用的 Outbox（旧 revision 从锁内读取）。事务内无外部调用；失败预留由 GC 回收。
- 媒体发布：每个媒体文件调用 Files reserve（`ref_type='moment'`, `ref_id=moment_id`, `scope_id=NULL`, `ref_version=1`, `use='image'|'video'`, `use_basis='owner'`），按 8 个文件分块；事务插入动态/媒体/目标，写确认事件（每批 ≤8 文件）。
- 删除动态/清除封面时，释放事件沿用原 `ref_id` 与原 `ref_version`，不得使用新版本导致无法释放旧引用。

### 6.7 Outbox claim（沿用现有 Outbox 语义）

```sql
WITH picked AS (
  SELECT id FROM outbox_events
  WHERE status = 'pending' AND available_at <= now()
  ORDER BY available_at, id
  FOR UPDATE SKIP LOCKED
  LIMIT $1
)
UPDATE outbox_events e
SET claimed_by = $2,
    claim_generation = e.claim_generation + 1,
    claim_expires_at = now() + $3::interval,
    attempts = e.attempts + 1,
    available_at = now() + $3::interval
FROM picked
WHERE e.id = picked.id
RETURNING e.*;
```

- Worker 发布成功并收到 JetStream ack 后才标记 `published`；失败按现有 Collaboration Outbox 相同的有界退避/失败记录/重试语义处理；不宣称跨系统原子性。

### 6.8 文件引用校验

```sql
-- moment
SELECT m.id, m.deleted_at,
       EXISTS (
         SELECT 1 FROM moment_media mm
         WHERE mm.moment_id = m.id AND mm.file_id = $1
       ) AS has_file
FROM moments m WHERE m.id = $2;

-- moment_cover
SELECT file_id, revision FROM moment_covers WHERE user_id = $1;
```

active/current_version 规则：`moment` 仅在该动态存在、未删除且媒体包含该文件时为 active，current_version=1；`moment_cover` 仅当当前 `file_id` 与 `revision` 都匹配时为 active，current_version 为当前 revision（无行时为 0/无）。返回结构与 Files Worker 的 VerifyResponse 一致。

## 7. 服务间内部契约

### 7.1 Identity

- 新入站 caller token：`SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN`；
- `POST /internal/v1/auth/sessions/verify` 允许 Social caller；请求/响应沿用现有 `AccessTokenRequest`/`AuthContext`；
- Social 配置 `SYNCWAVE_IDENTITY_INTERNAL_URL` + `SYNCWAVE_IDENTITY_SERVICE_TOKEN`（其值等于上述 token）；不缓存验证结果；Identity 失败 → 503。

### 7.2 Collaboration（仅 Social caller）

新入站 token：`SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN`；Social 使用 `SYNCWAVE_COLLABORATION_SERVICE_TOKEN`（同值）调用。

`POST /internal/v1/relationships/friend-snapshot`

```json
{"user_id": "200"}
```

响应：

```json
{"friend_ids": ["201", "202"], "snapshot_cursor": "17"}
```

- 返回该用户当前全部好友 ID（升序去重）与 owner relationship 版本；只读；仅 Social caller；不接受用户 token；
- 用于 Feed 候选过滤；失败 503；不得返回他人好友。

`POST /internal/v1/relationships/friend-status`

```json
{"user_id": "200", "target_user_ids": ["201", "202"]}
```

响应（与输入顺序一致）：

```json
{"items": [{"user_id": "201", "is_friend": true}, {"user_id": "202", "is_friend": false}]}
```

- target 1..100、唯一、非空；仅 Social caller；
- 好友/拉黑关系沿用 Collaboration 当前事实（拉黑会移除好友；Social 只接受 `is_friend=true`）；
- 用于可见性校验、发布目标校验、隐私设置校验和封面/资料访问校验。

### 7.3 Files

- 入站 token：`SYNCWAVE_FILES_SERVICE_SOCIAL_TOKEN`；Social 出站使用 `SYNCWAVE_FILES_SERVICE_TOKEN`（同值）；Social 调 `SYNCWAVE_FILES_INTERNAL_URL`；
- Social 调 `POST /internal/v1/files/references/reserve`，ref 类型仅 `moment`/`moment_cover`；每批 ≤8；Files 按 caller 约束只允许对应 ref 类型；
- Social 颁发 grant 使用 `SYNCWAVE_FILES_READ_GRANT_SECRET`；Files 校验 `purpose=moment` 时只接受 `iss=social`；
- Files Worker 校验引用：`moment`/`moment_cover` 调 Social `POST /internal/v1/file-references/verify`（入站 token `SYNCWAVE_SOCIAL_SERVICE_FILES_TOKEN`，Worker 出站 `SYNCWAVE_SOCIAL_SERVICE_TOKEN`，`SYNCWAVE_SOCIAL_INTERNAL_URL`）；其余 ref 类型继续 Collaboration；
- 契约请求/响应格式与现有 File Reference verify 相同：`items:[{file_id,ref_type,ref_id,scope_id?,ref_version}]`，响应 `items:[{file_id,ref_type,ref_id,active,current_version}]`；scope 对 moment/moment_cover 必须为空。

### 7.4 Social 内部引用校验

`POST /internal/v1/file-references/verify`；仅 Files caller token；items 1..50；只接受 `moment`/`moment_cover`；验证规则见 §6.8；格式不符 400；依赖数据库失败 503。

### 7.5 Outbox 事件

- 本变更只写 `file.reference.confirmed`/`file.reference.released`，schema_version=2，使用现有 Files Worker 可消费的 envelope；
- 对 `moment`：`aggregate_type='moment'`，`aggregate_id=moment_id`，`aggregate_version=1`，`payload` 含 `ref_type='moment'`、`ref_id=moment_id`、`ref_version=1`、`file_ids`（≤8）；
- 对 `moment_cover`：`aggregate_type='user'`，`aggregate_id=user_id`，`aggregate_version=revision`，payload 含 `ref_type='moment_cover'`、`ref_id=user_id`、`ref_version=revision`、`file_ids:[file_id]`；
- NATS subject：`events.files.file_reference.confirmed` / `events.files.file_reference.released`；由现有 `SYNCWAVE_FILES_REF_EVENTS` stream 捕获；新增 `social` NATS 用户只允许发布这些 subject 和必要的 JS ack/INFO 权限；不创建新的通用 stream；
- Social 不发布通知事件；不创建 Inbox；不为了未来消费者预建空表。

## 8. 并发、失败与恢复

- 动态行锁为写事务第一锁；发布/点赞/评论/删除均先锁动态（发布为插入新行，无既有行锁）；不会出现“先锁交互再锁动态”的逆序。
- 发布幂等：唯一键 + request_hash；并发同键同指纹只允许一条动态；败者按原指纹返回/冲突；Files 预留失败的未确认引用由 GC 回收。
- 点赞/评论/删除并发：动态行锁串行化同一动态的计数更新；事务提交后才返回成功；不会负计数。
- 好友/隐私检查在事务外；事务内复验动态本地可见性和未删除；外部依赖失败不降级为公开/空结果。好友撤销后的已提交动态读取仍按当前 Collaboration 事实重新判断。
- 文件引用：Files 预留成功但 Social 本地事务失败 → 返回失败、没有动态；Files 未确认引用按其现有宽限 GC。Social Outbox/Worker 故障 → 动态已持久化但引用待确认；Files GC 不得在宽限内删除；恢复后事件重放确认/释放。
- 数据库故障：请求失败（不伪装成功）；已提交动态/评论/点赞不丢；Outbox pending 在数据库恢复后继续。Identity/Collaboration/Files 不可用：相应请求 503；Feed 不返回空页假成功。
- 删除动态/清除封面与文件引用释放事件之间的最终一致窗口由 Files 引用确认/对账语义覆盖；失败重试有界并可观察。

## 9. 运行配置与观测

新增配置（示例文件位于 `deploy/config/`，不包含真实秘密）：

- `SYNCWAVE_BIND`、`SYNCWAVE_POSTGRES_URL`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`；
- `SYNCWAVE_IDENTITY_INTERNAL_URL` + `SYNCWAVE_IDENTITY_SERVICE_TOKEN`；
- `SYNCWAVE_COLLABORATION_INTERNAL_URL` + `SYNCWAVE_COLLABORATION_SERVICE_TOKEN`；
- `SYNCWAVE_FILES_INTERNAL_URL` + `SYNCWAVE_FILES_SERVICE_TOKEN` + `SYNCWAVE_FILES_READ_GRANT_SECRET`；
- `SYNCWAVE_SOCIAL_CURSOR_SECRET`；
- 迁移：`SYNCWAVE_SOCIAL_MIGRATE_POSTGRES_URL`；
- 出站 Worker：`SYNCWAVE_NATS_URL`、`SYNCWAVE_SOCIAL_NATS_USER`、`SYNCWAVE_SOCIAL_NATS_PASSWORD`、Outbox 租约/重试配置（沿用项目现有 Outbox 命名规则）；
- Files Worker 新增：`SYNCWAVE_SOCIAL_INTERNAL_URL`、`SYNCWAVE_SOCIAL_SERVICE_TOKEN`；
- Identity 新增：`SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN`；Collaboration 新增：`SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN`；Files 新增：`SYNCWAVE_FILES_SERVICE_SOCIAL_TOKEN`；
- Electron 新增 `SYNCWAVE_SOCIAL_ENDPOINT`（默认 loopback 17006）；所有服务 token 不得相同，不在日志/证据输出值。

观测：

- `GET /health/live`、`GET /health/ready`（Postgres required；Social server 无 Redis，不声明 NATS 依赖）；`GET /metrics` 低基数请求/错误/依赖失败计数；不记录正文、文件名、token、grant、DSN。
- 结构化日志 code 字段：`social_identity_unavailable`、`social_relationship_unavailable`、`social_files_reserve_rejected`、`social_files_reserve_unavailable`、`social_outbox_claim_failed`、`social_outbox_publish_failed`、`social_file_verify_*` 等；不输出动态正文/媒体字节。
- 验收观察项：Feed/详情 P99、like/comment 冲突率、Outbox pending/failed/age、Files 引用未确认数、依赖 503 分布、锁等待/连接数；无无限增长。

## 10. 明确未实现（不在本变更）

- 好友标签可见性（需 Collaboration 好友标签能力）、位置、@提醒/“提醒谁看”、互动消息 Inbox/推送/通知、评论表情回应、动态编辑、公共时间线/发现/话题/搜索、举报审核、转发/引用、仅时间范围可见、离线推送、WebSocket 帧、统一 `/v1/sync` 的 Social 片段、生产部署/签名发布。
- 若后续加入，按新的 OpenSpec 变更/验收计划，不通过兼容分支或旧版本数据逻辑强行插入本变更。

## 11. 验收关联

- 验收门禁、fixture、性能/故障/UI/安全矩阵见 [验收计划](social-moments-acceptance-plan.md)；
- UI 契约见 [UI 设计合同](social-moments-ui-design-contract.md)；
- 变更工件见 [OpenSpec 设计](../../openspec/changes/social-moments/design.md)。
