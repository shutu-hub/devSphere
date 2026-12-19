# Design

> Lead 确认（2026-12-16）：本设计的迁移顺序（pin 0005 → room avatar 0006 → im-stickers 预计 0007）、room scope 释放（同时覆盖 message/room_avatar）、文件级 grant 而无 context claims、Files 侧 sticker_favorite 接口预留但不在本变更交付收藏用户链路、数值默认（25MiB/5MiB、8192px/16,777,216 像素/120 帧/64M 累计解码像素、缩略图 best-effort/长边 320）、CSP 仅增 `img-src ... blob:` 及 Files UI 组件登记均已被 [Lead 裁决 §8](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md) 确认；实现前若改值必须同步本 change 的 spec/tasks/验收计划。当前状态：规划完成，尚未 Apply/实现。

## Context

本变更是微信式基础 IM 的 Files 波次（Wave 3）规划：在真实的 Identity、Collaboration、Realtime 与 Electron/React 桌面上增加 Files 新服务、文件类消息和群头像。它不重做 P1 的认证、房间/消息幂等、Outbox/Router 与同步恢复，也不重写正在实现的 G2 联系人/群和置顶变更。

当前代码事实（2026-12-16，规划时点）：

- `syncwave-rust/services/files` 只有占位 README；Cargo workspace 只有 platform/identity/collaboration/realtime。
- `Service` 枚举只有 Identity/Collaboration/Realtime；`IdNamespace::Files = 4` 已存在但没有 Files 服务/实例配置。
- Identity 内部 caller 只有 Collaboration/Realtime；没有 Files 的会话验证 caller。
- Collaboration 迁移已有 `0001`、`0002`（无外键基线）、`0003_contacts_and_blocks.sql`、`0004_group_management.sql`（G2 进行中）；置顶 `0005` 尚未落地。`im-no-foreign-keys` 已实现并自测，两库当前 FK=0。
- 尚无 MinIO、Files bucket、Files 引用事件 stream/consumer/DLQ、`Service::Files` 或 Files 本地数据库/角色。
- G2 仍在实现中；其设计包含 sync token v3、`rooms.profile_version`、群角色/成员语义与 WS **v2**（尚未升级）；置顶变更要求追加 `0005`。G2/pin 的既有行为不复制进本变更，本变更只在其上追加文件消息与群头像增量。
- G2 设计当时明确把群头像列为 Non-Goals；本轮 lead 已裁决提前纳入并在 pin `0005` 之后以独立迁移实现。Collaboration 设计草案建议的 `0006_sticker_favorites.sql` 因此让位于本变更的 `0006_room_avatar.sql`；收藏迁移须顺延到 `im-stickers`（预计 `0007`），见下文“已解决冲突”。
- Web 设计草案的群头像“后置/无字段”、WS 查询参数候选、读 grant `ctx`/响应 `items` 等候选字段只作为设计输入；本轮已由 lead 明确 WS `Sec-WebSocket-Protocol` gate，并由本设计在 Files/Collaboration/Web 间冻结最小、一致的接口。本变更不修改这些输入文档，只定义实现合同。

设计输入：

- [Lead 第一阶段决策](../../../docs/refactor/wechat-im-parity/phase-1-decisions.md)，尤其下载 grant、上传、引用事件、收藏边界、群头像后置、WS v3 子协议与资源裁决。
- [整体执行计划](../../../docs/refactor/wechat-im-parity-plan.md)、[Files 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/files-design.md)、[Realtime 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/realtime-design.md)、[Web 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/web-design.md) 与 [Collaboration 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/collaboration-design.md)。
- [G2 design](../g2-contacts-groups/design.md) 与 [置顶 design](../im-conversation-pin/design.md)；[im-files 验收计划](../../../docs/engineering/im-files-acceptance-plan.md)。
- 本项目 [OpenSpec 主规格目录](../../../openspec/specs/) 当前为空；本变更新建 `files`、`file-messages`、`room-avatar`、`files-ui` 四个能力，不改任何已归档主规格。

本文件在 Apply 前是规划/冻结输入。除本文件与同一 change 的 artifacts/验收计划外，本轮没有代码、配置、迁移、依赖或测试改动；不得把设计当成已实现或已通过。

## Goals / Non-Goals

**Goals**

1. 真实 Files 服务：独立 PostgreSQL 数据库/迁移/角色、真实私有 MinIO、服务端代理单请求流式上传、元数据/字节/缩略图下载、受控图像/安全检查、限额、失败清理、真实健康探测与最小权限。
2. 真实文件访问授权：Collaboration 以当前事实签发 30s HMAC file grant，Files 本地验证并每次经 Identity 验证会话，不回调 Collaboration；没有上传者永久豁免，没有对象 URL/预签名/ID 不可猜即授权。
3. 真实引用生命周期：消息/群头像的 Files reserve → 本地业务事务 + 最小 Outbox → 独立 Files 引用事件 → Files confirm/release；撤回、群解散房间 scope 释放、回收站/GC/未确认对账失败安全。
4. 文件类消息：`image`/`file`/`sticker` 严格单 file_id 规范 JSON，复用现有消息/同步/历史；发送前预留、原有幂等与事务内无外部调用的 P1 不变量不变。
5. WS protocol v3 精确 `Sec-WebSocket-Protocol` gate 与帧版本；旧 v2 客户端明确拒绝；Router 不消费 Files 事件；不新增业务帧类型；sync 仍使用 G2 v3、不升 v4。
6. 群头像作为本变更范围：独立 Collaboration 迁移 `0006_room_avatar.sql`、owner/admin 权限/`profile_version`、Files `room_avatar` 预留/确认/释放、当前成员读授权、摘要/详情/`/sync` 字段和 Web UI 合同。
7. 由 service owner 分工的可执行任务和真实 PostgreSQL/MinIO/NATS/Electron 验收；所有受影响 SQL 的 EXPLAIN/P99、元数据与字节测量分离、失败/权限/撤销/GC 与独立验收。

**Non-Goals**

- 不实现 `user_sticker_favorites`、收藏 API/列表/“我的表情”/“最近使用”/保存收到的表情、收藏同步 v4、命名 custom emoji、sticker pack/商店/导入/分享或用户自定义表情 UI。Files 仅先支持所需引用类型/内部接口/grant 用途；完整收藏链路和验收归后续 `im-stickers`。
- 不实现、不复制 G2 联系人/群管理/好友门禁语义、置顶、DND/Notifications、搜索、消息编辑、转发/@提及、系统消息、语音/视频/RTC/Social/公开群、审批入群、举报/限流/病毒扫描/配额、全局管理员绕过。
- 不实现消息多文件、caption、上传断点续传、预签名直传、内容去重、用户删除文件、管理员硬删、对象公开访问、群头像公开 URL、生产部署、生产备份/回滚演练或归档/提交。
- 不在本变更实现 `/sync` v4、收藏页段、收藏 outbox `aggregate_type='user'` DDL 或收藏 UI（后续 `im-stickers`）。
- 本变更不增加 HTTP `/sync` 客户端版本 header/gate；旧 HTTP 客户端的残余风险与同窗口升级要求须在验收报告中如实记录，不能以 WS 拒绝冒充全部旧客户端都已拒绝。

## Decisions

### D1. Owner、数据边界、ID 与迁移顺序

- **Files** 独占 `files`（展示元数据、对象字节/缩略图、purpose、state、owner/bound 时间）与 `file_references`（引用生命保护、scope、版本），以及本 bucket 的对象清理。Files 不读 Collaboration 数据库、不决定消息可见性/收藏有效性/群权限。
- **Collaboration** 拥有房间、成员、消息、群资料/头像字段、读 grant 的签发、Outbox 与业务版本；它只在事务内写自己的事实和文件引用 Outbox，不调用 Files（reserve 在事务外、确认/释放经 Outbox 异步消费）。
- **Identity** 只负责用户认证/会话验证，并为 Files 增加最小内部 caller；不复制文件授权或业务事实。
- **Realtime** 只负责 WS/Protocol/Gateway/Router；不新增 Files 事件消费者、不解析文件内容、不新增业务源表/SQL。
- **Web/Electron** Main 独占 token/grant/网络/本地文件系统边界，renderer 只有窄 UI/IPC。
- **迁移**：Files 作为新库从 `0001` 建立（`files`、`file_references` 与 runtime GRANT）；Collaboration 仅在 G2 `0004` 与 pin `0005` 之后追加 `0006_room_avatar.sql`；消息内容类型与 file ref 事件**不需要** Collaboration 表 DDL（不新增消息列/消息文件表/收藏表/Outbox `aggregate_type` 扩展）。本变更不改 `0001`–`0005`。
- **ID**：所有业务 ID 使用 BIGINT Sonyflake（JSON 十进制字符串），Files 生产服务使用预留的 `IdNamespace::Files=4` 与 platform 分配的实例 ID，不复用其它 namespace；集成测试显式使用测试 generator/namespace，不能写生产 ID 或用随机值替代雪花。`file_references` 使用 `(file_id, ref_type, ref_id)` 规范化复合主键，无自己的行 ID；`rooms.avatar_file_id` 保存 Files ID。
- **无外键**：`files`/`file_references`/`rooms.avatar_file_id` 均无 FK、无 UUID、无触发器；跨服务完整性由受信 API + 业务事务 + 版本 + Outbox/Files 对账 + 真实集成测试保证。既有 `im-no-foreign-keys` 是完成前提，测试保存两库 FK=0 与迁移后 FK=0。
- **迁移冲突解决**：本变更采用 `0006_room_avatar.sql`（lead 本轮明确要求），不采用 Collaboration 草案曾建议的 `0006_sticker_favorites.sql`。后续 `im-stickers` 的收藏表/`favorite_version`/`removed_at`/`aggregate_type='user'` 迁移必须顺延（预计 `0007`）并重新检查编号；本变更不越权修改 Collaboration/G2 草案，需由 lead 协调后续 change 更新。此为已解决的设计冲突，不是未决问题；但须在最终报告中让 lead 看到编号差异。

### D2. Files 数据库、约束与引用模型

Files `0001_init_files.sql` 建立（示意 SQL，最终列名/约束名在实现前由 lead 冻结；类型/语义不得弱化）：

```sql
-- 新数据库 syncwave_files；runtime 无 DDL；无外键；无 UUID。
CREATE TABLE files (
    id            bigint PRIMARY KEY,
    owner_id      bigint NOT NULL,
    purpose       text NOT NULL,               -- message | sticker | room_avatar
    state         text NOT NULL,               -- uploading | ready | deleting
    name          text NOT NULL,
    content_type  text,
    size          bigint NOT NULL DEFAULT 0,
    width         integer,
    height        integer,
    has_thumbnail boolean NOT NULL DEFAULT false,
    bound_at      timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT files_owner_positive CHECK (owner_id > 0),
    CONSTRAINT files_purpose_valid CHECK (purpose IN ('message','sticker','room_avatar')),
    CONSTRAINT files_state_valid CHECK (state IN ('uploading','ready','deleting')),
    CONSTRAINT files_size_nonnegative CHECK (size >= 0),
    CONSTRAINT files_ready_positive_size CHECK (state <> 'ready' OR size > 0),
    CONSTRAINT files_ready_has_type CHECK (state <> 'ready' OR content_type IS NOT NULL),
    CONSTRAINT files_dimensions_pair CHECK ((width IS NULL) = (height IS NULL)),
    CONSTRAINT files_dimensions_positive CHECK (width IS NULL OR (width > 0 AND height > 0)),
    CONSTRAINT files_ready_image_dims CHECK (
        state <> 'ready'
        OR content_type NOT IN ('image/png','image/jpeg','image/gif','image/webp')
        OR (width IS NOT NULL AND height IS NOT NULL)
    ),
    CONSTRAINT files_name_len CHECK (char_length(name) BETWEEN 1 AND 200)
);
CREATE INDEX files_gc_idx ON files (state, updated_at, id);

CREATE TABLE file_references (
    file_id       bigint NOT NULL,
    ref_type      text NOT NULL,               -- message | room_avatar | sticker_favorite
    ref_id        bigint NOT NULL,             -- message_id / room_id / user_id
    scope_id      bigint,                      -- room_id for message and room_avatar; NULL for sticker_favorite
    ref_version   bigint NOT NULL,             -- business-owner monotonic version of this reference
    confirmed_at  timestamptz,                 -- NULL = reservation, non-NULL = confirmed
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (file_id, ref_type, ref_id),
    CONSTRAINT file_references_type_valid CHECK (ref_type IN ('message','room_avatar','sticker_favorite')),
    CONSTRAINT file_references_ids_positive CHECK (file_id > 0 AND ref_id > 0),
    CONSTRAINT file_references_version_positive CHECK (ref_version > 0),
    CONSTRAINT file_references_scope_rule CHECK (
        (ref_type IN ('message','room_avatar') AND scope_id IS NOT NULL AND scope_id > 0)
        OR (ref_type = 'sticker_favorite' AND scope_id IS NULL)
    )
);
-- 生命周期定位索引，不是授权索引：
CREATE INDEX file_references_scope_idx ON file_references (scope_id, file_id) WHERE scope_id IS NOT NULL;
CREATE INDEX file_references_reserved_idx ON file_references (created_at, file_id) WHERE confirmed_at IS NULL;
GRANT SELECT, INSERT, UPDATE, DELETE ON files, file_references TO syncwave_files_runtime;
```

- `scope_id` 仅用于生命周期批量定位（解散房间释放）与引用清理，不携带业务权限、展示元数据或跨库事实副本；它不是 SQL 外键。
- **本变更对 `room_avatar` 的冻结**：`scope_id=room_id`（不是 NULL），`ref_id=room_id`，`ref_version=profile_version`；这样群解散的同一房间 scope release 可以一次批量释放该房间 message 和 room_avatar 引用。此决定取代 Files 设计草案中 `room_avatar.scope_id=NULL` 的旧候选；`file_references_scope_idx` 相应覆盖 `scope_id IS NOT NULL`，而不是只覆盖 message。
- `ref_type='message'`：`ref_id=预生成 message_id`，`scope_id=room_id`，`ref_version=1`（撤回 release 用新 message version）；M1 Collaboration 每消息恰一 item，Files 内部校验 `items` 边界（最多 8，防滥用），但 Collaboration 合同拒绝 !=1。
- `ref_type='room_avatar'`：仅 active group 的 owner/admin 能让 Collaboration 以其 owner 文件 reserve；Files 校验 purpose=room_avatar、安全位图、actor 为 owner。一次替换在同一 room 事务内写新版本 confirm 与旧版本 release。
- `ref_type='sticker_favorite'`：为后续 `im-stickers` 预留；`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`，Files 支持安全位图与版本守卫；本变更不产生此类事件/关系/UI。
- `files.bound_at` 在第一次有效 confirm 设置；绑定后所有读取（包括 owner）都需要 grant。`has_thumbnail` 对应当前对象存在性；缩略图生成失败不撤回安全位图，但不得假报 true（详见 D3）。
- 迁移验证：fresh DB 从 0→1；空库/已有数据升级；重复 migrator 幂等；`pg_constraint`/`pg_indexes`/GRANT 快照、FK 计数 0、UUID 列 0、runtime 仅 DML、migrator 仅显式迁移；preflight/约束失败应阻断而非放宽约束。

### D3. Files 外部 API、上传、对象存储与错误语义

采用 [Files 设计草案](../../../docs/refactor/wechat-im-parity/design-drafts/files-design.md) 的路径与最小语义，本设计冻结的关键点如下（最终列名/错误枚举由实现前 lead 复核；不得弱化语义）：

| 方法与路径 | 认证/授权 | 请求/成功响应 | 要点 |
| --- | --- | --- | --- |
| `POST /v1/files` | Identity access token（读 body 前认证） | 头 `X-Syncwave-Purpose`（message/sticker/room_avatar）、可选 percent-encoded `X-Syncwave-Filename`、必需 `Content-Length`、`Authorization`；原字节 body；`201` + `FileView` | 单请求/单文件代理，staging → 校验 → final；无预签名/分片/续传/去重；忽略客户端 `Content-Type` |
| `GET /v1/files/{file_id}` | Identity；owner 未绑定可无 grant；绑定后 owner/非 owner 都必须 grant | `200` + `FileView` | 只返回 ready、展示所需最小字段；无 owner/purpose/state/bound_at/URL/key |
| `POST /v1/files/metadata` | Identity；每项按 owner/grant 规则 | body `{"items":[{"file_id":"...","grant":"..."?}]}`（≤50）；`200` + `{"files":[...]}` | 只返回允许且 ready 项，拒绝/过期项省略；grant 仅在该 JSON 请求体（不进 URL/query/renderer） |
| `GET /v1/files/{file_id}/content` | Identity；owner 未绑定可无 grant，否则必须有效 grant；头 `X-Syncwave-File-Grant` | `200`/`206` 字节或 `304`/`416`；可 `Range`/`If-None-Match`/`If-Range` | 不重定向 MinIO；服务端派生的类型与安全响应头 |
| `GET /v1/files/{file_id}/thumbnail` | 同 content | `200 image/png`/`304` | 仅 `has_thumbnail=true`；不支持 Range；同样安全头 |
| `POST /internal/v1/files/references/reserve` | 仅 Files 发给 Collaboration 的服务 token（常量时间） | 见 D5；200/400/403/404/409/503，失败不部分预留 | 不接受用户 token，不提供 confirm/release HTTP |

- `FileView` 原子段：`id`、`name`、`content_type`、`size`、`width`、`height`、`has_thumbnail`；不返回 `url`、`thumb_url`、`storage_key`、`owner_id`、`purpose` 或授权凭证。`width/height` 对非图片为 null。
- **上传流**：Files 先校验 purpose/filename/length/Identity，再流式写 staging；按实际读取计数和已声明大小上限双重截断；不整文件内存缓冲。上传 purpose 大小上限默认 `message` 25 MiB、`sticker` 5 MiB、`room_avatar` 5 MiB；Content-Length 缺失 411 `length_required`，超限 413 `payload_too_large`，空/损坏图像 400 `file_empty`/`image_invalid`/`image_limit_exceeded`，活动内容/不支持格式 415 `unsupported_media_type`；上传文件名默认 `file`、最多 200 字符、展示名净化，不从原始文件名生成对象 key。上述字节/像素/帧值与缩略图策略沿用 files-design 候选默认，作为本变更冻结输入；若 lead 在 Apply 前改值，需同步 spec、测试与验收计划，不得单方改断言。
- **内容校验**：Files 以服务端字节嗅探和完整解码确定类型；只允许 PNG/JPEG/GIF/WebP 生成安全位图和缩略图；拒绝 SVG/HTML/XHTML/XML/JavaScript/CSS；通用 `message` 附件的同格式二进制可以作为不透明文件保存，但若嗅探为位图必须按图像限制验证；只允许安全位图 inline，其余强制 attachment。`image`/`sticker` 消息及 `room_avatar` 使用的文件必须验证为安全位图；消息 content_type 与客户端 MIME/扩展名不是安全依据。
- **缩略图**：有界生成、重编码 PNG、长边 ≤320、剥除 EXIF/方向元数据；成功 → `has_thumbnail=true`；有界失败/超限 → 原安全位图仍可 ready、`has_thumbnail=false` 并记录指标，不假报缩略图或阻塞原图安全读取。原始字节保留原样（不重编码），原图 EXIF/GPS 隐私删除不在本轮，作为记录风险；若将来要求，应另立重编码策略。
- **对象存储**：bucket 名默认 `syncwave-files`（测试用独立 bucket），匿名/公共策略关闭，Files 是唯一业务凭据持有者；对象 key 服务端生成 `staging/{file_id}`、`original/{file_id}`、`thumbnail/{file_id}`；不写入客户端可控路径；不做预签名/重定向。staging 先写，校验后服务端 Copy 到 final；失败不产生可见 ready；对象/DB 不一致按指标/告警处理，不伪造内容。ETag 由不可变文件 ID 派生，不把 MinIO ETag 作为授权。
- **读取响应**：`Content-Type` 由 Files DB 存储的事实决定；`Content-Disposition` 安全位图可 inline，其余 attachment；设置 `X-Content-Type-Options: nosniff`、`Content-Security-Policy: default-src 'none'; sandbox`（或项目等同限制）、`Referrer-Policy: no-referrer`、`Cache-Control: private, no-store`；Range 单段/416；ETag/304。无授权时不读 MinIO、不返回部分字节/元数据。
- **错误**：外部缺失/无权/删除/正在删除统一 `file_not_found` 404；过期但签名/绑定有效的单文件 grant 为 `401 file_grant_expired`；Identity token/会话无效 `401 unauthorized`；依赖不可用 `503 dependency_unavailable`；上传错误按上表稳定 code；不输出驱动/连接串/对象 key。批量元数据中不允许/过期项省略。内部 reserve 可用更精确错误（`file_unavailable`/`file_reference_forbidden`/`reference_conflict` 等）但 Collaboration 对外映射为不泄露存在性的稳定业务错误，Web Main 再映射为其 `FileError` 稳定码；不在错误中回显 Files/DB/MinIO 细节。
- **认证矩阵**：客户端 Files 外部 API 用 Identity access token + 绑定文件的 grant；Collaboration→Files reserve 用 Files 颁发的服务 token；Files server→Identity sessions/verify 用 Identity 颁发的 Files caller token；Files worker→Collaboration verify 用 Collaboration 颁发的 Files caller token；Files server/worker→DB 用 `syncwave_files_runtime`；migrator 仅显式迁移用 `syncwave_files_migrator`。内部调用不接受用户 token，客户端不能调用内部路径。
- **租户/服务权限**：Files 对每个外部请求都验证 Identity 当前会话，不信任客户端 user_id 头；grant 绑定 audience=files。

### D4. File grant 契约与撤销窗口

- 读 grant 由 Collaboration 以**当前数据库事实**签发，Files 本地验证，**不回调 Collaboration**，每次外部 Files 请求再经 Identity 验证当前会话；Files 不使用 `file_references` 行或对象 key 作为授权。
- **签发端点**：`POST /v1/file-grants`（Collaboration，用户 access token），请求 `{"items":[{"file_id":"...","context":{...}}]}`，最多 50 项；本变更启用的 context 为 `{"kind":"message","message_id":"..."}` 和 `{"kind":"room_avatar","room_id":"..."}`。`sticker_favorite` 收藏 context 属后续 `im-stickers`，本变更不交付其用户链路。响应只含允许项：

  ```json
  {"grants":[{"file_id":"<id>","grant":"v1.<payload>.<hmac>","expires_at":"<UTC RFC3339>"}]}
  ```

  拒绝项省略，不返回 grant/错误细节/文件存在性。Web Main 每个具体操作请求新 grant；不跨操作缓存。Files 错误码和 Main `FileError` 的映射由 Web 任务落实。
- **Grant 字段**：`X-Syncwave-File-Grant` 携带 `v1.<base64url(payload)>.<base64url(HMAC-SHA256)>`；payload claims 为 `v=1`、`iss=collaboration`、`aud=files`、`sub=user_id`、`sid=session_id`、`fid=file_id`、`purpose` ∈ `message|room_avatar|sticker_favorite`（最后者为后续收藏接口预留）、`iat`、`exp`。TTL 固定上限 30s，`exp <= iat+30s`；不续期，过期后重新申请；可选 `jti` 若使用仅用于关联，不作为一次性状态（Range/重试在有效期内需多次使用同一 grant）。grant 不放 URL/query，不写日志/renderer。
- **上下文绑定**：grant 是“文件 + 用户 + 会话 + 用途”的文件级凭证；消息/房间上下文（message_id/room_id、成员可见性、撤回、当前头像等）在 Collaboration **签发时**按当前事实检查，不在 Files 端再次绑定具体 message_id/room_id。这是对 phase-1“purpose/context”在本轮的最具体、可执行落法，与最新 lead 消息（user/session/file/purpose/expiry）及 Collaboration 设计对齐；Web 草案候选 `ctx` 与 Files 草案旧 `items` 响应名不在本变更使用。不得在此之外宣称 per-message 撤销。
- **权限检查**（由 Collaboration 做）：
  - message：消息存在、房间 active、请求者 active 成员、消息在当前 `join_seq` 之后、未撤回、content 为文件类且当前确实引用该 file_id；不因好友关系解除/拉黑拒绝既有 direct 历史文件（active direct 成员仍可读），但 G2 的新发送门禁仍生效。
  - room_avatar：房间 active、请求者 active 成员、当前 `avatar_file_id == file_id`；direct 房间/无头像无 grant。
  - sticker_favorite（未来）：仅当前 Collaborative 收藏关系，与来源房间成员无关；本变更不实现。
  - 撤回/成员移除/退出/解散/头像替换/清空后，Collaboration 对新 grant 立即拒绝；已签发 grant 最多 30s；已经开始字节流不可撤回。grant 签发响应不含文件元数据/对象位置。
- **Files 验证**：验证格式/HMAC 常量时间、`iss/aud/v`、时效、Identity 当前 user/session 与 `sub/sid`、`fid` 与请求 file_id、purpose 与 Files 自身事实（message 只要求文件 ready，具体可见性由签发者保证；`sticker_favorite` 要求安全位图；`room_avatar` 要求 purpose=room_avatar 且安全位图）；检查文件 ready/未删除、绑定/owner-unbound 规则。只有上传 owner + `bound_at IS NULL` 可无 grant 读取；已绑定后无永久豁免。过期/错误绑定/会话无效的响应见 D3，且不读 MinIO。
- **服务端不缓存**：Files 不缓存授权，不把“已验证过一次”当后续请求依据；每次请求重新验证 Identity 会话 + grant。grant 以独立 HMAC 密钥 `SYNCWAVE_FILES_READ_GRANT_SECRET` 与 sync token/服务 token 隔离。

### D5. 消息发送、撤回、引用预留与业务版本

- **内容**（详见 `file-messages`）：四类 `text/plain|image|file|sticker`；文件类 content 恰为规范紧凑 JSON `{"file_id":"<十进制雪花>"}`，每条恰一文件；`content` 上限 8192、无元数据/URL/base64；请求指纹保持 `SHA-256(content_type+0x00+content)`。不新增消息列/表。
- **发送顺序**（HTTP 与 WS 内部发送共用服务函数）：
  1. 校验客户端内容/类型和 8192 上限；
  2. 对文件类消息先按既有唯一键做快速幂等预检查（读已提交）；同指纹立即返回 ACK 且**完全跳过 Files**，不同指纹 `message_conflict`；
  3. 预生成 message_id，在事务外以 Collaboration 服务 token 调用 Files reserve：`ref_type=message`、`ref_id=message_id`、`scope_id=room_id`、`ref_version=1`、`actor_user_id=sender`、`items=[{file_id,use,use_basis}]`。`use` 为 image/file/sticker；本变更 Collaboration 对所有文件消息以 `use_basis=owner` 调用，Files 校验 owner 与 purpose/安全位图（sticker 的活跃收藏断言属后续 `im-stickers`，本变更不生成；Files favorite 接口先就绪）。失败/不可用不自动重试、不产生本地消息；
  4. 开始本地 PostgreSQL 事务，锁房间，重查原键（同指纹 ACK / 异指纹冲突），复验 active、成员、个人/全员禁言、direct 好友门禁、文件类 content 形状；使用预生成 message_id 写消息、room 序号/变更日志、`message.created` Outbox；同一事务插入 `file.reference.confirmed`（aggregate=message、version=1）与既有的读已读更新；整个事务无外部网络调用；已预生成但未确认的预留交给 Files 对账/GC；
  5. 提交后返回 persisted ACK；Outbox Worker 发布到独立 Files stream，Files confirm 异步；读取依赖 grant + 当前 ready 文件，不等待 confirm 完成。
  - 已有键同 ACK 即使后续文件撤回/移除/解散也仍返回原 ACK；不使用“删除/重建 message”或 Files 结果重算历史。
  - 预留成功但本地事务失败/同键竞争/资格变化：零消息、零 room_event、零 confirmed；未确认预留由 Files 对账（核验 Collaboration 当前事实）释放。文件在预留期间受保护，不丢失/不越过授权。
  - 服务/外部调用失败：文件类消息返回稳定依赖/不可用错误，不分配 room_seq；文本消息路径不受影响。
- **撤回**：保持 sender-only/可见/active/无时限/无管理员代撤/无硬删；读取旧消息时捕获文件类内容里的 file_id，随后清空 content、保留 content_type、version+1，同一事务写 `message.updated`（无 content，Router 既有校验不变）和 `file.reference.released`（aggregate=message、ref_version=新 version）。撤回后新 grant 无资格；旧 grant 最多 30s；消息/引用在 Files 异步清理。
- **成员/好友/解散**：成员退出/移除、好友删除/拉黑**不释放**消息文件引用（direct active 成员的历史继续可读；G2 的新发送门禁独立）；群解散写一个房间 scope 释放事件，批量 release 该房间 message + room_avatar 引用，不逐消息枚举、不释放 sticker_favorite。群解散的本地事务/消息/房间行为沿用 G2，不新增消息级历史删除。
- **群头像**：设置/替换在事务外 reserve 新文件，事务内更新房间字段/版本并写 confirm（新）和 release（旧），清空写 release；详见 D8。
- **引用版本规则**：reserve 同引用身份/版本幂等；更高版本把引用重置为未确认（绑定版本随业务版本增长）；更低版本 409；confirm 只更新已存在且版本匹配的预留，不创建引用；release 只删除严格更新的版本；重复/乱序/迟到事件安全。`file.scope.released` 按 scope_id 批量，不受单条引用版本约束，但只有在房间解散事务之后由 Outbox 发布；它只命中带 scope 的 message/room_avatar。
- **Outbox 与事件**：
  - 新事件类型（schema_version 保持 2）：`file.reference.confirmed`、`file.reference.released`、`file.scope.released`。payload 最小为 `ref_type/ref_id/scope_id?/ref_version/file_ids[]` 或 `scope_type/scope_id`，只含引用身份/版本/file_ids，绝不含消息正文/文件名/MIME/尺寸/对象 key/URL。
  - 业务聚合：message ref 使用 `aggregate_type=message, aggregate_id=message_id, aggregate_version=message version`（confirm 为 1；release 为新 version）；room avatar/scope 使用 `aggregate_type=room, aggregate_id=room_id, aggregate_version=profile_version/acl_version`；未来 sticker_favorite 用 `aggregate_type=user, aggregate_id=user_id, aggregate_version=favorite_version`（本变更不产生，也不改 outbox CHECK）。
  - **scope_type**：本变更冻结群解散使用 `file.scope.released` 且 `scope_type="room"`, `scope_id=room_id`，一次批量释放 message+room_avatar。该决定取代草案中的 `scope_type="message"` 仅释放消息，以满足 lead “room avatar 同房作用域/事件处理”的后续裁决；实现时 Collaboration 的解散事务与设计文档需按此更新，Router 仍不消费。若不采用此房 scope，则必须另行明确如何以更高版本释放 room_avatar，不能留空。
  - Outbox Worker 只把三类事件映射到独立 Files subject，仍只 schema 2；未知映射失败。事件只经 Files stream，不发布到 `events.collaboration.>`；Router 不订阅、不解析 File 事件；不从 `message.created` 正文反推引用。

### D6. Files 引用工作器、NATS 拓扑、对账与 GC

- **资源命名（本设计冻结候选，platform/lead 实现时按 setup 与 ACL 落地）**：
  - Stream `SYNCWAVE_FILES_REF_EVENTS`，subjects `events.files.file_reference.confirmed`、`events.files.file_reference.released`、`events.files.file_reference.scope.released`，过滤前缀 `events.files.file_reference.>`；file storage，默认保留 7d、max_bytes 32MiB、max_message_size 256KiB。
  - DLQ stream `SYNCWAVE_FILES_REF_DLQ`，subject `events.files.dlq`，默认保留 7d、max_bytes 16MiB；durable pull consumer `files-reference-reconciler`，DeliverPolicy All，显式 ACK，ack_wait 30s，max_deliver 10。容量不得挤占现有 collaboration stream 64MiB / realtime DLQ 32MiB 的 NATS 文件存储预算；平台/Verification 需按真实 `max_file_store` 与实测使用量调整并记录，不能挤掉既有流。
  - NATS users：outbox 增加对 `events.files.file_reference.>` 的 publish 与 Files stream info/consumer 必要权限；Files worker 用户仅能消费自己的 durable、publish DLQ 与必要 JetStream API/`_INBOX.>`；Realtime 用户无 Files stream 权限；setup 用户创建 stream/consumer/DLQ。ACL 用真实负向测试验证，不只看配置。
  - Files server 不依赖 NATS；worker 独立启动，NATS/MinIO/DB/Collaboration 校验失败不能静默空转。
- **消费语义**：ACK 必须在 DB 提交后；confirm/release 在单个短事务中按自然键/版本处理；事件重复/乱序/丢失不会使已释放引用复活或误删高版本。未知 event_type、不支持 schema_version、畸形 payload、永久冲突先在 DLQ 持久发布成功后再 ACK；DLQ 发布失败不 ACK。Files 不建 Inbox 表或 GC 任务表，不解析消息正文。
- **未确认对账**：worker 选择超过配置 horizon 的 reserved 引用，按 ≤50 批量调用 Collaboration 内部 `POST /internal/v1/file-references/verify`（仅 Files caller token）：输入最小引用身份/版本，输出 active/当前版本等布尔/版本信息，不返回正文/文件元数据。当前支持 message 与 room_avatar：message 在房间 active、消息存在、未撤回且 content 仍引用 file 时为 active；room_avatar 在房间 active、当前 avatar_file_id=file_id 时为 active（更高 profile_version 的同类成功替换使旧引用 inactive）。active 则确认，不活跃且版本未变则释放；核验失败/超时保持预留，不释放。`sticker_favorite` 的 verify/链路属 `im-stickers`，本变更 Files 接口就绪但不产生此类预留/用户 E2E；该后续扩展需在 im-stickers 加 Collaboration verify。
- **GC 默认配置**（测试可用配置覆盖；默认值随 files-design 候选由 lead 最终复核）：未确认对账 horizon=1h；未绑定 ready/上传失败宽限=24h；已释放无引用宽限=7d；worker/GC 周期=5min；对象清理对不存在视为成功；批量有界。GC 先标记 `deleting`、删除对象（原+缩略图）成功后再删 DB 行；MinIO 故障保持 deleting 重试。永不删除存在 reserved/confirmed 引用的文件；释放/对账只影响无引用文件的 `updated_at` 起点。扫描只限本项目 bucket 的 staging/original/thumbnail 前缀与本 Files DB；未知对象不擅自删除。未绑定文件可被 GC；`files.bound_at` 或引用变化不丢对象。GC 与预留/确认/释放通过文件行锁/版本检查安全交错；不提供用户直接删除/强制硬删 API。
- **失败/恢复**：Files worker 重启、NATS/Outbox 重放、MinIO 中断、DB 事务失败、确认事件丢失、群解散 scope 事件迟到/重复、消费者批量失败均需真实故障注入验收；已确认引用即使 release 丢失也只会延迟回收，不造成越权/丢数据；缺失对象只告警/拒绝，不伪造字节。

### D7. WS protocol v3、Gateway gate 与 Router/同步边界

- **协议升级**：启用 image/file/sticker 的同一窗口，WS 从 v2 升 **v3**；所有帧 `version=3`，`connection.ready.version=3`。协议常量在 Realtime Gateway/Router 与 Web/Main 客户端同时升；旧 v2 客户端被拒绝，不静默丢帧。
- **子协议 gate**：客户端连接必须提供 `Sec-WebSocket-Protocol: syncwave.ws.v3`；Gateway 在 WebSocket 升级**之前**验证（且必须在解析/消费 WS ticket、写租约、Identity 调用之前），缺失/错误/旧 v2/非法协议头返回 HTTP 400 `unsupported_protocol`，不消费 ticket、不写租约；失败后同一 ticket 的既有一次性语义不被破坏。101 必须回显选中的 `syncwave.ws.v3`。ticket 前缀继续 `wst2`，不新增/改写票据格式。具体 axum/HTTP header 接入由 Realtime owner 实现；客户端核对 101 子协议和 ready version。
- **帧与错误**：所有帧 version=3；帧版本不符/未知帧/二进制等按既有协议错误关闭（1008），不静默处理；不新增业务帧类型；错误结构沿用项目 envelope。客户端不兼容时进入终止协议状态，不做无限重连；网络断开才按既有重连策略。
- **混合版本**：Gateway 与 Router 必须在同一发布中升级，节点/内部投递发现协议版本不一致时 fail-closed 并记录低基数日志/指标；不能把 v3 帧包装成 v2。
- **Router**：不订阅 Files stream，不新增文件引用事件解析，不解析 content 中的 file_id，不新增业务表/SQL；继续只按既有消息/房间事件和 active 成员/版本路由。文件消息只把 content_type/content 作为既有 MessageView 透传。
- **Sync**：`/v1/sync` token 仍是 G2 的 v3（共享 codec 含 contacts 等页段）；本变更不新增页段、不升 v4；消息类型经既有 MessageView/last_message、群头像经 room-avatar 的加性字段收敛。旧 v2 token 的 reset 由 G2 规则负责。不新增 HTTP `/sync` 客户端版本 header/gate；旧 HTTP 客户端风险与协调发布窗口记录到验收计划，不能宣称所有旧客户端都已拒绝。`/sync` BFF 保持透传和 2MiB 上限，不解析脚本/文件元数据。
- **Gateway/Client**：Gateway 不做文件 content 校验，HTTP/WS 共用 Collaboration 发送服务；Main 用子协议连接并校验；renderer 不直接接触 WebSocket/票据。旧 `/sync` v3 及既有帧/租约/会话撤销语义回归。

### D8. 群头像（本变更纳入）与 `0006_room_avatar.sql`

- **迁移**：在 G2 `0004_group_management.sql` 和 pin `0005_conversation_pin.sql` 之后，Collaboration 新增 `0006_room_avatar.sql`：

  ```sql
  ALTER TABLE rooms ADD COLUMN avatar_file_id bigint;
  ALTER TABLE rooms
    ADD CONSTRAINT rooms_avatar_positive CHECK (avatar_file_id IS NULL OR avatar_file_id > 0),
    ADD CONSTRAINT rooms_direct_no_avatar CHECK (type <> 'direct' OR avatar_file_id IS NULL);
  ```

  无外键、无新表、无索引、无默认值、无元数据/URL、无触发器；existing rows NULL；direct 房间恒为 NULL。可由 migrator 显式执行；runtime 无 DDL。该字段归 Collaboration，Files 只保存 file ID 对应对象/元数据。
- **API**：扩展现有 `PATCH /v1/rooms/{id}`（不新增路径）：body 可带 `name?`、`announcement?`、`avatar_file_id?`（十进制字符串或显式 `null`）与既有 `expected_profile_version`，至少一个群资料字段；权限/错误/响应沿用 G2 的 group profile API。owner/admin、active group、无全局管理员绕过；direct/disbanded 拒绝；普通成员 403。`avatar_file_id` 只接受当前操作者自己经 Files 上传、ready、purpose=room_avatar 的安全位图（owner 断言由 Files reserve 校验）；不能绑定他人文件、非安全位图或错误 purpose。
- **版本与并发**：`profile_version` 作为群资料版本，实际改变 name/announcement/avatar_file_id 任意一项时递增一次；全 no-op 不递增、不发事件、不调用 Files reserve；并发资料请求用房间锁 + expected 版本，最多一个成功，其他 `profile_version_conflict`。成功响应/RoomDetail 含 avatar_file_id/profile_version；不写消息/room_events/WS 帧，不推进消息序号或 `last_activity_at`；不产生系统消息。
- **写入流程**：
  1. owner/admin 为新的非空头像：事务外以 Files reserve 占用/校验新文件（ref_type=room_avatar、ref_id/room scope=room_id、ref_version=本请求将产生的新 profile_version，即 expected+1），Files 校验 owner、purpose=room_avatar、安全位图；若 expected 版本在预读后已变，按现有规则失败/重查。
  2. 本地事务锁房间，复验 active、owner/admin 角色、expected 版本与当前 avatar 值；若实际 avatar 与请求相同且无其他变化 → no-op；否则更新字段、版本，并在同一事务写 `file.reference.confirmed`（新文件）及如有旧头像的 `file.reference.released`（旧文件，aggregate=room，新 profile_version）；事务无外部调用。
  3. 提交后返回；Files 异步 confirm/release。若事务失败/冲突/权限变化，房间不变，未确认预留由 Files 对账；旧头像保持。
  4. 清空（显式 null）不需要新文件 reserve：事务置 NULL、版本递增一次、写旧引用 release；即使 Files 暂不可用，本地清空与排队释放仍须能进行（但不会伪造 Files 成功或读取）。设置/替换时 Files 不可用须失败且房间不变。
  - 预读只用于避免无意义 reserve，最终权限/版本由锁内事务决定；不得在事务内调用 Files/Identity。对同一头像值/相同请求的重复提交若为 no-op，不得发出确认/释放或递增版本。
- **读取授权**：`POST /v1/file-grants` 支持 `context.kind=room_avatar, room_id`；仅 active 群当前 active 成员、房间 `avatar_file_id` 等于请求 file_id 时签发 purpose=room_avatar 的 30s grant；非成员/退出/移除/解散/旧头像/无头像/直接房间拒绝。grant 是文件级，上下文在签发时校验；旧 grant ≤30s，开始字节流不撤回。上传 owner 绑定前可无 grant 预览；绑定后所有读取需 grant；不存在公开/默认头像 URL，未设置时 UI 用主题占位。
- **同步与资料**：`RoomSummary`/`RoomDetail`/`/v1/sync` 房间摘要加 `avatar_file_id`（可 NULL）与既有 `profile_version`；不返回文件名/MIME/大小/缩略图/URL；direct 为 NULL。只更新显示和版本，不写新的用户控制/消息/room 事件；其他设备下一轮 sync/详情或操作响应收敛，旧版本迟到摘要不得覆盖新状态。头像变更不新增 WS 帧/不升 sync v4。
- **引用生命周期**：room_avatar 引用 `scope_id=room_id`（见 D2）；替换/清空以新 profile_version release 旧文件；群解散走 `file.scope.released` scope_type=room 批量释放该房间 message+room_avatar（不释放收藏引用，不逐消息）。成员移除/退出、好友删除/拉黑不释放；Files 对象在无引用宽限后 GC。
- **UI**：Web/G2 UI 合同在实现前必须增补群头像展示与 owner/admin 上传/替换/移除行为（files-ui 能力）；本变更 plan 完整定义 UI 行为，但由 Web owner 后续实现/测试。不得在 G2 既有 UI 合同中留下“后置/无字段”的旧结论作为最终状态；这是实现任务的一部分。
- **迁移冲突**：`0006_room_avatar.sql` 与 Collaboration 设计草案的 `0006_sticker_favorites.sql` 冲突时，以本轮 lead 明确序号为准；`im-stickers` 必须使用后续编号（预计 0007）并重新验证。

### D9. 平台、部署、MinIO/NATS provisioning 与健康

- **新增资源**：Files HTTP `127.0.0.1:17005`（本地绑定；Main 默认 endpoint 由 `SYNCWAVE_FILES_ENDPOINT` 提供，绝不由 renderer 读取/暴露 MinIO）；MinIO 本地 API `127.0.0.1:29000`、console `127.0.0.1:29001`，镜像固定 `minio/minio:RELEASE.2025-07-23T15-54-02Z@sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0`，使用本项目独立 named volume/service；**不得使用/触碰其它项目的 19000/19001 端口、容器、卷或数据**。Compose 只新增本项目 MinIO/DB 初始化/角色/NATS 资源；服务进程/证书/production 部署不在本轮。
- **DB/角色**：新数据库 `syncwave_files`；`syncwave_files_runtime`（DML 两表，必要时序列无额外）；`syncwave_files_migrator`（显式迁移/DDL）；在真实 PostgreSQL 上 provisioning，角色权限与空库迁移测试。Files migrator 独立运行，不在服务启动时自动迁移；不删除已有卷/用户数据。MinIO 服务用户只有本项目 bucket 的最小权限，不以 root 运行 Files；bucket 未存在时启动失败而非自动建桶。
- **NATS/Outbox**：platform setup 创建 `SYNCWAVE_FILES_REF_EVENTS`、`SYNCWAVE_FILES_REF_DLQ`、durable `files-reference-reconciler`，扩展 outbox publish ACL，Files 用户最小权限；setup 配置与文档由 platform/lead 维护。NATS 账户 `max_file_store` 与磁盘容量必须覆盖新增两流和既有流且有 headroom，验收记录实际值；默认 32MiB/16MiB 可按真实测量调整，不挤掉现有流。Outbox Worker 启动/启用校验 Files stream/配置完整；缺失时可见失败或明确门控，不能静默发往 Collaboration stream/不发布。Router 不获 Files stream ACL。
- **平台代码**：`syncwave-platform` 新增 `Service::Files`（默认 port 17005；DB/role/migrator/migrate 配置；服务名 `files`；Files server 不需要 Redis/NATS）；增加可被判定的外部 readiness 探针接口（使 `/health/ready` 在现有 PG 检查之外包含 Files 的 `object_storage` required 检查，例如向通用健康依赖注册异步探针；platform 不引入业务/对象存储耦合，判定/超时/状态格式保持一致）。具体 Rust 签名由 platform owner 在实现中冻结，但 `/health/ready` 必须真实探测 PostgreSQL 与 MinIO 且任一失败返回 503、恢复后恢复；不能用假就绪/忽略 MinIO。`Config::from_env(Service::Files)` 要拒绝误配、支持 migrator 入口且不要求 server Redis/NATS；`Service::Files` 的默认 port 和 Files endpoint 用于 Main 配置。平台新增探针不得破坏现有服务健康响应格式/指标。
- **Identity**：新增 Files 内部 caller token/allowlist（仅 sessions/verify 等必要接口）；Files server 每次外部请求调用真实 Identity 验证。Files token 与 Collaboration/Realtime caller 相互独立，保存常量时间校验。
- **配置命名（本变更冻结建议；实现前由 lead 复核）**：Files server：`SYNCWAVE_BIND`、`SYNCWAVE_POSTGRES_URL`、`SYNCWAVE_SNOWFLAKE_INSTANCE_ID`、`SYNCWAVE_IDENTITY_INTERNAL_URL`、`SYNCWAVE_IDENTITY_SERVICE_TOKEN`（Files caller）、`SYNCWAVE_FILES_READ_GRANT_SECRET`、`SYNCWAVE_FILES_SERVICE_COLLABORATION_TOKEN`、`SYNCWAVE_FILES_S3_ENDPOINT/REGION/BUCKET/ACCESS_KEY/SECRET_KEY/FORCE_PATH_STYLE`；migrator `SYNCWAVE_FILES_MIGRATE_POSTGRES_URL`；worker 增加 `SYNCWAVE_NATS_URL`、`SYNCWAVE_FILES_NATS_USER/PASSWORD`、`SYNCWAVE_FILES_REF_STREAM/CONSUMER`、`SYNCWAVE_FILES_REF_DLQ_SUBJECT`、`SYNCWAVE_COLLABORATION_INTERNAL_URL`、`SYNCWAVE_COLLABORATION_SERVICE_TOKEN`（Files→Collab caller）、宽限/周期配置；Collaboration：`SYNCWAVE_FILES_INTERNAL_URL`、`SYNCWAVE_FILES_SERVICE_TOKEN`（must match Files accepted Collaboration token）、`SYNCWAVE_FILES_READ_GRANT_SECRET`、`SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN`（Files caller）、Outbox Files stream 配置；Identity：`SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN`；Web Main：`SYNCWAVE_FILES_ENDPOINT` 默认 `http://127.0.0.1:17005`。所有 env 样例只占位、不写真实秘密；由 platform 集成。Files server 的 NATS 不是必需；worker 不需要 HTTP port。
- **服务健康/启动**：Files `/health/live` 与 `/health/ready` 通过共享平台输出；ready 至少 `postgres` + `object_storage`；身份未配置、bucket 不存在/不可访问、MinIO/Database 故障时不得报告 ready；`object_storage` 真实 HeadBucket/List 权限探测，不是配置存在检查。服务启动验证配置/bucket；worker 启动验证 DB/MinIO/NATS/Collaboration 配置（外部调用失败可按 worker 重试但不静默空转）。
- **环境依赖**：真实 PostgreSQL、Identity、Files、MinIO、NATS/Outbox、Collaboration、Realtime 与真实打包 Electron；无 mock/内存替身。Electron 直接启动受工作区 ACL 限制，按环境注记将打包应用复制到正常 ACL 临时路径并保持 Chromium sandbox；不使用 `--no-sandbox`。

### D10. Web/Electron 合同

- **Main 边界**：新增窄 `window.syncwave.files` 命名空间（`pickUpload`/`cancelUpload`/`retryUpload`/`onUpload`/`readMetadata`/`readImage`/`saveFile`/`cancelOperation` 等），参数/返回固定、无任意 URL/headers/method/body/路径；`shared/api/desktop.ts` 类型扩展。`FileContext` 本变更扩展 `{kind:'message',messageId}` 与 `{kind:'room_avatar',roomId}`；`sticker_favorite` 上下文属后续 `im-stickers`，本变更不暴露收藏操作。上传 target 扩展为 `image|file|sticker|room_avatar`；`sticker` target 在本变更用于上传自己的图片并发送 sticker 消息（不是收藏），`room_avatar` 用于群头像。renderer 不接触 token/grant/minio/路径/任意 endpoint；Main 按当前账号会话获取授权；`/v1/file-grants` 与 `/v1/files*` 不进入 renderer 可调用的 chat 路由白名单。
- **URL/授权传递**：Main 为 content/thumbnail/单文件读取把 grant 放 `X-Syncwave-File-Grant` 头；批量元数据把每项 grant 放 Files JSON 请求体（files-design 约束）；grant 不写 URL/query/renderer/日志。Main 验证响应、mime 属于安全位图白名单、大小/取消/账号 epoch；图片字节以有界 ArrayBuffer 经 IPC 返回，CSP 仅允许受控图片源（`img-src` 增加 `blob:`，由 Web/安全 owner 审核，`connect-src` 保持打包 none/开发 self，不放宽 script/object/frame/form）；Blob URL 只从 Main 返回字节创建、组件卸载/账号切换/会话结束 revoke。备选自定义协议/临时文件路径/file:// 均不采用（files-ui 规格）。不用 `dangerouslySetInnerHTML`，不自动打开/外部打开附件；保存必须用户手势经系统保存对话框；拒绝任意 navigation/new window/权限。
- **流程**：上传由原生选择器选择单文件、显示真实进度、取消/失败/重试；上传成功 201 ready 后才可发送；上传失败/取消重试产生新文件 ID，消息发送结果未知的重试仍用原 `client_msg_id/content/file_id` 的 P1 幂等身份（不得通过换 file ID 绕过幂等），两者在 UI 上区分。一次仅一个未完成附件；画面不用 caption；发送后消息以真实服务端 ACK/同步为准。图片/文件消息显示先判撤回；文件元数据通过 Main/Files 获取（批读≤50、合并并发，不 N+1）；文件消息不因内容是图片而自动转图片；预览需明确 Dialog，保存需明确用户操作；sticker 只显示安全位图；撤回/移除/GC/无权限显示安全不可用占位。自有图片可经 sticker target 上传并发送；本变更不显示“我的表情/收藏/最近使用/保存收到的表情”菜单或假数据。群头像 UI 显示列表/顶部/群信息，owner/admin 可上传/替换/移除（Files purpose=room_avatar + PATCH expected_profile_version），普通成员只读，direct/无头像/失败用占位，版本冲突刷新不自动重试；无障碍/对比度/44px/键盘/焦点/390px/reduced motion 沿用桌面 UI 合同。
- **合同增补**：Web owner 必须在实现前增补 `docs/engineering/desktop-ui-design-contract.md`、G2 群资料 UI 合同与受影响设计文档：文件/表情消息、输入上传、预览/保存、群头像、CSP `blob:`、Main/IPC 白名单/错误/状态；文件 UI 能力与测试按其落地。不得保留 G2 草案“群头像后置/无字段”的说法作为最终 UI 合同；本变更不改写 G2 既有 change 文件，增补/实现由 Web/G2 owner 在正式 Apply 时完成（本轮只定义）。
- **WS 客户端**：Main 用 `WebSocket(url, ['syncwave.ws.v3'])`（或等价原生 API）并核对 101 子协议、ready/所有帧 version=3；不兼容进入终态错误、不无限重连；renderer 不接触 WS/票据。更新 pending/消息/同步 validator 支持四种 content_type，文件类必须严格规范 JSON；未知/畸形安全占位。旧 v2 客户端完全被拒；旧 HTTP 客户端在发布窗口前必须升级，具体风险在验收报告记录。
- **账号/生命周期**：Main 按文档分离 authEpoch/sessionEpoch，token refresh 不取消同账号文件任务；logout/切换账号/关闭窗口取消并清理任务/blob/Blob URL；新账号不得复用旧 uploadId/operationId；文件任务不跨会话泄漏。错误映射只给稳定本地错误，不传原始 Files/Collab/Identity 错误、SQL、路径、对象 key、token/grant。
- **Electron 验证**：真实打包应用复制到普通 ACL 临时路径并保持 sandbox，验证上传/预览/保存/群头像与 CSP；不以开发模式、`--no-sandbox`、mock 文件 API 替代。

### D11. 查询、索引、性能与验收输入

- 所有新增/受影响运行时 DML 必须在代表性数据与真实参数上执行真实 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，目标点查/唯一键/索引范围 P99 ≤5ms、多表列表/同步页 ≤10ms；JSON 接口 P99 <100ms、核心 ≤50ms；无未批准大表 Seq Scan/无界排序/OFFSET。不得用小数据/内存估算。
- **SQL 影响清单（验收必须覆盖，不限于）**：
  - Files：上传 INSERT、finalize UPDATE、`files` 单查/按 id 列表、GC 候选（`files_gc_idx`）、reserve `SELECT ... FOR UPDATE` + 版本 upsert/INSERT、confirm UPDATE、release DELETE（按自然键+版本）、scope release 批量 SELECT/DELETE（`file_references_scope_idx`）、未确认核对选择（`file_references_reserved_idx`）、文件/引用删除与 `updated_at` 触点、每个批量上限和锁。
  - Collaboration 消息：发送前快速幂等预检查（`messages` 唯一键 `(room_id,sender_id,client_msg_id)`）、锁内发送/序号/room_events/Outbox（复用事务查询并新增 confirmed Outbox 插入）、撤回时读取旧 content/file_id 的查询、文件 release Outbox、群解散 scope Outbox（与 G2 解散路径同事务）；消息 content 不变所以无新列索引，但发送额外查询需测量。
  - Collaboration 读取/群头像：grant 端点的 message 上下文查询（messages 主键、房间 active、active member/join_seq、content 校验）与 room_avatar 查询（rooms 主键 + active member，字段/状态）；verify 端点的 message/room 查询；`PATCH /v1/rooms/{id}` 的房间锁/更新/版本检查；RoomSummary/RoomDetail/`/sync` 房间目录读取新增 avatar_file_id（单列读取，无 JOIN 放大）；不新增索引的论证与执行计划。
  - Files 内部核验回写、worker 批处理/GC/对账与 reconcile 失败重试的数据库查询/锁/连接数。
  - Identity：新增 Files caller 只改变授权映射，不新增业务查询；现有 sessions/verify 查询回归。Realtime：无新 SQL；Router/Gateway 回归。
- **采样与预算**：公开新接口至少 20 次真实调用；核心功能按 1/5/10 并发各 ≥100 次；核心 JSON 性能 1/5/10 各 ≥1000 有效样本（明确分母，报告 P50/P95/P99/吞吐/错误/超时/CPU/内存/SQL/锁/连接/回落）；Files 元数据/授权等 JSON 接口的 P99 与**字节传输**分开测量。字节上传/下载另按尺寸（如 1KiB/1MiB/10MiB 及 25MiB 边界）与 1/5/10 并发记录成功/失败/首字节/总时长/吞吐/取消/409/416/断连恢复；不得用传输总耗时冒充元数据 P99。健康/故障/重启至少两轮真实 MinIO/NATS/DB/服务停止/恢复与保留观察窗口；具体数字、种子与失败分母在验收计划冻结。验收种子至少覆盖 100k Files、真实对象与代表性房间/消息/成员规模；测试不得依赖固定样例或 mock。
- **验收**：以 [im-files 验收计划](../../../docs/engineering/im-files-acceptance-plan.md) 为准；本设计只提供查询/接口冻结输入，不声称已执行或已通过。所有受影响 SQL 的 EXPLAIN/P99、字节/权限/撤销/GC/WS gate/群头像/真实 Electron、独立 Agent 验收缺一不可。

### D12. 迁移、发布与回退

1. **前置**：G2 `0003`/`0004` 与 sync v3/rooms 字段/角色 UI 已实现并完成其 own 验收；pin `0005` 已实现并完成；`im-no-foreign-keys` FK=0 基线保留；最终 revision/环境/权限/配置冻结。当前 G2 进行中，故本变更 Apply/验收在此条件完成前保持 blocked。不得将 G2/pin 内容复制到此迁移或测试里假装前置完成。
2. **迁移顺序**：先 Files DB 空库→`0001`（独立于 Collaboration）并 provisioning 角色/Migrator；Collaboration 在 `0004`/`0005` 已应用后执行 `0006_room_avatar.sql`；Files 服务/worker、NATS stream/consumer/DLQ/ACL、Identity caller、Collaboration reserve/verify/grant/Outbox、Realtime v3 gate、Web/Main 在同窗口就绪后启用新消息类型/群头像。Files stream/ACL 未 provisioning 前不得启用文件消息；旧 v2 客户端不能在窗口内继续连接。部署与服务迁移不自动在启动时运行；migrator 显式执行，幂等重复迁移测试。
3. **升级验证**：fresh DB 与已有 P1/G2/pin 数据；迁移前后约束/索引/GRANT/数据行/消息序号/已读不变（avatar 新列为空）；FK/UUID 计数 0；运行时角色不可 DDL/跨库；MinIO 不匿名；旧数据/旧群/旧 direct 兼容；不删除旧数据。
4. **回退**：迁移只追加不重写历史；不允许单边回退 `0006` 删除用户使用的头像，不允许回退 Files bucket 清理或丢引用事件。若必须回退新消息/WS v3 窗口，旧协议/旧客户端已经产生的文件消息无法被旧版本安全显示，因此只能在受控环境按 lead 授权停写并保留数据，不能静默降级为文本/假数据；生产回退不在本轮范围。Files 代码回退需保留 DB/对象和引用，由授权流程处理。开发/测试清理只限本项目本次尝试资源，不碰其它项目/用户数据。

## Dependencies, Owner Split and Shared-File Ownership

### 跨变更依赖与顺序

| 依赖 | 状态（本轮规划时） | 本变更要求 |
| --- | --- | --- |
| `im-no-foreign-keys` | 已完成并自测（独立最终验收待统一复核）；两库 FK=0、迁移 0002 | 所有新表/字段无 FK；验收核对 FK/UUID 计数与 runtime 权限；不修改旧迁移 |
| G2 `g2-contacts-groups` | 正在实现/未完成；迁移 0003/0004，sync v3、rooms/成员/角色/`profile_version`、WS 仍 v2 | 本变更在其成果上追加；不复制联系人/群管理、不修改 G2 change；前置未完成则 blocked；本变更将 WS 升 v3（G2 的 WS v2 状态被替代） |
| `im-conversation-pin` | 规划中；迁移 0005 | 必须在 `0006_room_avatar` 前实现/应用；不复制置顶或 preferences 逻辑 |
| `im-stickers`（未来） | 未开始 | 收藏表/收藏 API/UI/sync v4/最近使用及 Collaboration 收藏校验/verify、`aggregate_type='user'` 后续交付；Files 在本变更为 `sticker_favorite` 引用/grant purpose/favorite 断言做好接口；收藏迁移顺延为 0007；不得在本变更伪造收藏 E2E |
| Lead/platform 资源与调用 | Files/Identity/NATS/MinIO/DB 资源尚未实现 | 见 D9；所有真实依赖/ACL/健康由 platform/lead/各 owner 实现并真实验证 |

### Owner 与共享文件所有权

| Owner | 主要文件/职责 | 说明/依赖 |
| --- | --- | --- |
| **platform/lead** | `syncwave-rust/Cargo.toml`（workspace 成员/依赖审阅）、`syncwave-rust/crates/platform/**`（`Service::Files`、health 探针、Config/migrator）、`deploy/compose/**`、`deploy/config/**`、NATS setup/ACL、MinIO/DB 角色 provisioning、`syncwave-web` 配置注入 | 独占共享平台/部署文件；给 Files owner 提供 crate/DB/MinIO/NATS/Identity 集成；不把业务 HTTP/表放进 platform；Files server 非 Redis/NATS |
| **Identity** | `syncwave-rust/services/identity/src/{config.rs,http.rs}` 及自有测试/环境样例；caller token | 只新增 Files caller/allowlist，不改认证/session 对外语义；Files server 用其 sessions/verify |
| **Files** | 新增 `syncwave-rust/services/files/**`（server/worker/migrate、迁移 0001、API、对象/缩略图、grant 验证、引用/GC、测试夹具/文档） | 不修改其它服务源文件/共享部署文件；通过 platform 构造的接口接入；Files 外部 API/env 按 D3/D9 |
| **Collaboration** | `syncwave-rust/services/collaboration/migrations/0006_room_avatar.sql`、消息/发送/撤回、Files reserve 客户端、grant 端点、Files verify 端点、Outbox Worker 新事件映射/ACL 配置消费、群头像 PATCH/资料/同步字段、Outbox 事务、自有测试 | 迁移编号依赖 pin 0005；不新增消息文件表/收藏表/Outbox user；不直接调 Files 读授权；事务内无 Files 调用；与 Realtime 同发布窗口切 WS v3 |
| **Realtime** | `syncwave-rust/services/realtime/src/{protocol.rs,gateway.rs,router.rs,...}`、Gateway/Router 协议常量/子协议 gate、测试 | 不新增 SQL/业务表/Files 消费/新帧；Gateway/Router 同版本；检查 ticket 在拒绝前未消费/无租约 |
| **Web** | `syncwave-web/**`（Main/Preload files、`shared/api/desktop.ts`、chat 路由白名单、Main WS 子协议、renderer 文件/图片/表情/群头像 UI、CSP/index/main 安全测试、真实打包 Electron）及 `docs/engineering/desktop-ui-design-contract.md`/G2 UI 合同增补 | 不修改 Rust 业务/共享 Files 规则；不自行实现收藏 UI；不直接点 Files/MinIO；按 D10 实现；依赖平台配置 `SYNCWAVE_FILES_ENDPOINT`、Collaboration grants/avatars、Files API、Realtime v3、G2 UI 基础 |
| **Verification（独立验收）** | 验收计划、查询种子/EXPLAIN、真实故障/安全/性能/Electron 证据（新目录，例如 `docs/engineering/evidence/wechat-im-parity/im-files/<attempt>/`）；独立 Agent 结论 | 证据绑定 revision/env/seed；不参与实现的新 Agent 最终给出 passed/failed/blocked；不把实现者自测/本规划当通过；不伪造数字，环境不足如实 blocked |

共享文件只由其 owner 修改；跨 owner 变更通过任务协调/接口合同，不能在别人拥有的文件中顺手改。`deploy/compose`、NATS setup/ACL、workspace/Cargo.lock、环境示例由 platform/lead 统一修改；Files 只拥有新 crate 文件。UI 设计合同增补由 Web owner 执行，依赖本 change 的 spec/design/验收计划；G2/pin/Collaboration 输入文档不修改为“让规格一致”而在本任务改写，需在其 owner 授权流程中处理。

## Risks / Trade-offs

| 风险/取舍 | 影响 | 缓解/决策 |
| --- | --- | --- |
| G2 尚在实现、pin 未落地 | 迁移编号/字段/群 UI 可能变化；本变更无法 Apply | 在任务 1 设置硬依赖门禁；本变更不复制 G2/pin；若前置未满足则 blocked；Apply 前复核 `0004`/`0005`/profile_version/role/membership 语义 |
| 读授权不回调，撤权最多 30s | 已签 grant/已开始流不能即时撤销 | Lead 已接受 30s 窗口；新 grant 立即按当前事实拒绝；UI 不宣称即时撤销/倒计时；测试覆盖窗口和开始流；零窗口需改用代理鉴权并重设计（不在本变更） |
| `0006_room_avatar` 与草案收藏 0006 冲突 | 迁移顺序/未来变更冲突 | 本轮 lead 明确选择 avatar 0006；im-stickers 顺延 0007 并复核；本变更不执行/不修改其它 change |
| 房间 scope release 扩到 room_avatar | 与现有草案 scope_type=message 及 scope_id=NULL 不同 | 本设计按 lead 的“同房作用域/事件处理”落为 room scope，更新 Collaboration 解散/文件事件与 Files check/index；实现前 lead 复核（最终报告列出）；不采用“只释放 message、遗漏头像” |
| WS v3 是破坏性协议升级，HTTP `/sync` 无 gate | 旧 v2 WS 被拒绝；旧 HTTP 客户端可能读新内容异常 | Lead 决定 WS 子协议 gate；同窗口升级 Gateway/Router/Web/服务；发布窗口与残余 HTTP 风险写入验收；必要时另行申请 HTTP gate，不以 WS gate 代替声称全部旧客户端已拒绝 |
| Files 缩略图选择 best-effort/大小/像素限额尚未最终由 lead 数字冻结 | 验收阈值/测试期望 | 继承 files-design 候选数值并冻结为本设计默认；apply 前可调，但必须同步 spec/测试/验收；测试覆盖成功、失败（has_thumbnail=false）、限额拒绝 |
| 图片/文件安全与资源滥用 | 解压炸弹、活动内容、大文件、Object URL、路径穿越、CSP 扩宽 | 服务端嗅探+完整解码+限额+有界并发；拒绝 SVG/HTML；不公开 bucket；CSP 只加 blob；renderer 不取路径/token；真实安全负向测试；病毒扫描/配额不在本轮，记录风险 |
| Files 不可用/故障与消息可用性 | 文件消息无法发送/读取；GC/对账延迟 | 文本消息路径独立；Files reserve 失败不写消息；reserve 使已提交消息文件受保护；确认事件丢失由 verify 对账；GC 先对象后 DB、幂等重试；真实故障/重启测试 |
| 引用事件与 Outbox 异步 | 读取/UI 不能等 confirm；事件乱序/重复/丢 | 读取靠 grant + ready 文件；版本守卫/幂等确认/release；无 Inbox 但自然键+版本；DLQ 持久；对账接口；真实 NATS/Outbox 重启/重放测试 |
| 上传者永久豁免/ID 可猜 | 越权读取 | 绑定后 grant 必需（owner 同）；无公开 URL；owner-unbound 仅未绑定且当前会话；授权不靠 file_id；Files 本地验证 + Identity 每次 |
| NATS 新增流挤占容量/ACL 放宽 | 既有 realtime/collab 流故障或越权订阅 | 独立 stream/consumer/DLQ，默认容量/保留有界；平台测量与 headroom；真实负向 ACL；Router 不订阅；异常 DLQ；不将 Files 事件发 Collaboration stream |
| 收藏部分就绪但未交付 E2E | 用户可能误解“上传是收藏” | 文档/UI/API 明确收藏关系/收藏页/同步 v4 不在本变更；Files 接口只做预留；验收不虚假通过收藏 E2E；im-stickers 后续全覆盖 |
| 多 owner 共享文件/并行实现 | 冲突/接口漂移 | D5-D10 冻结接口/字段/命名；共享文件 owner 表；按依赖顺序；集成前 contract tests/真实依赖测试；Verification 独立 |
| 不实现通知/搜索/病毒扫描/配额/外部对象私有合规/群头像 EXIF 清洗 | 产品/合规风险/无上限 | 明确非目标/记录债务；本轮不声称生产级完整；如需要另立变更/设计；图片原始 EXIF 保留风险记录 |
| 前端文件字节经 IPC/Blob 内存 | 大图/并发内存与 Blob 泄漏/CSP 扩宽 | 有界上限、取消/revoke/账号清理、仅安全位图、单附件/批并发上限、真实打包 Electron 测试；自定义协议/临时文件方案否决；CSP 最小扩宽 |
| G2 UI 合同/实现尚无群头像、收藏 UI 未来 | 实现不一致/假 UI | Web owner 增补桌面 UI 合同与 G2 群资料合同后再实现；spec/测试定义状态；不伪造群头像/我的表情；未来 im-stickers 负责收藏 UI |
| 迁移编号/文档草案陈旧（0006 收藏、scope_type message、grant response items/ctx、room_avatar scope NULL、错误码 file_not_found vs UI） | 实现者误读 | 本设计明确冲突解决/默认；tasks 首项核对；最终报告列出需 lead/其他 owner 同步的草案差异；验收按本变更经 lead 冻结后的合同执行 |
| 真实测试成本高（MinIO/NATS/Electron/故障/性能） | 进度/环境阻塞 | 先建失败基线/真实依赖 harness，再全矩阵；不可用如实 blocked，不以 mock 替代；任务按 owner 拆分；独立验收 |

## Migration Plan

1. **Apply 前**：lead 冻结本 change artifacts/本设计默认与未决项（具体数字/stream 名/grant 响应/scope release/错误码层、G2/pin 前置）并授权实现。确认 `openspec validate im-files --strict` 通过、验收计划冻结草案；确认 G2+pin 完成、迁移版本和 FK=0 基线；确认共享文件 owner 与依赖顺序。
2. **Platform/Files 基础**：provision `syncwave_files` DB/runtime/migrator role、真实 MinIO（29000/29001、固定 digest、bucket/最小权限用户）、Files migration 0001、Files crate/Service::Files/ready probe/MinIO probe、NATS stream/consumer/DLQ/ACL、Identity Files caller、env 样例与共享配置。完成后真实迁移/权限/health/ACL/字节 smoke 与失败基线。
3. **Files 能力**：上传/元数据/读取/grant 验证、内部 reserve/引用模型、Files 事件消费/DLQ、对账/GC/worker、失败/并发/撤销/字节/缩略图/安全与真实 MinIO/NATS 测试；与 Files-service spec 全场景对应。
4. **Collaboration/Realtime**：在 G2/pin 已应用的真实 DB 上加 0006；扩展 PATCH/资料/sync/字段/grant/verify；实现消息内容类型/预生成/reserve/事务/撤回/Outbox 映射/scope release；升 WS v3 gate/帧版本并更新 Router 常量；真实 PG/Grant/Outbox/NATS/WS 负向/混合版本测试。
5. **Web/Electron**：更新 UI 合同/CSP 决策与 Main files 运行时/IPC；上传/文件/图片/表情/群头像 UI；WS v3 客户端；真实打包 Electron 在普通 ACL 临时路径、保持 sandbox 的 E2E 与安全/无障碍；无需改 G2 既有 change，仅增补合同/实现。
6. **验证/独立验收**：按验收计划执行真实 PG/MinIO/NATS/Redis/Identity/Collaboration/Realtime/Electron、种子 EXPLAIN/P99、字节分离、故障/重启、权限/撤销/安全/GC/WS gate/群头像/收藏边界；实现者自测后由未参与实现的新 Agent 复核并仅输出 passed/failed/blocked；证据绑定最终 revision/env/seed 并脱敏；更新验收计划执行记录（由 lead/verification owner 授权）。不自动提交/推送/归档/发布。
7. **未纳入 Apply/验收的**：收藏关系/收藏 UI/sync v4/最近使用（`im-stickers`）、通知/搜索/RTC/生产部署/生产回滚；本变更不得把这些标成 passed。若任何必需项阻塞/环境不可用时结论必须 `blocked` 或 `failed`，不得用其它通过项抵消。

## Residual Assumptions and Follow-ups（默认处理与报告，非向用户提问）

下列点没有阻断本轮规划；按 lead “未决点按裁决默认处理并报告、不询问用户”的要求先给出可冻结默认，实现前需 lead 复核并在需要时同步其他 owner 的文档/规格：

1. 数值默认（大小/像素/帧/缩略图 best-effort 及宽限/对账周期）继承 files-design 候选；本设计已把它们写成默认/验收输入，若 lead 在 Apply 前调整，必须同步 `files`/`files-ui` spec、任务与验收计划。缩略图本设计明确采用“失败不阻塞安全位图 ready、has_thumbnail=false 并记录指标”的候选，而不是另一条“生成失败即拒绝上传”的候选。
2. Grant 响应采用 Files 草案 `{"grants":[...]}`（不是 Web 草案候选 `items`）；grant claims 使用 `purpose` 表示文件级用途/上下文类别，不包含 `ctx` 或 message_id/room_id 绑定；具体上下文在签发时校验。响应字段/错误映射由 Web Main 与 Collaboration 在实现前按本设计对齐（不是请求用户决策）。
3. 错误码分层：Files 外部读统一 `file_not_found`/`file_grant_expired`；上传 `payload_too_large` 等；Web Main 的稳定 FileError 用 `file_unavailable`/`file_too_large`，Collaboration 对外不泄露内部存在性。三层名称不同但映射固定，验收按各自层级断言。
4. 群解散 scope release 采用 `scope_type="room"` + `scope_id=room_id`，同时覆盖 message 与 room_avatar；这与 Collaboration 设计草案消息-only/room_avatar 后续及 Files 草案 room_avatar `scope_id=NULL` 不同，是本轮为 lead 已纳入群头像而作的默认整合，实现前请 lead 确认；如不采用，则必须设计 room_avatar 解散释放的等版本机制，不能在验收时忽略旧头像引用。
5. `im-stickers` 收藏迁移编号顺延（预计 0007）、Collaboration `aggregate_type='user'` 扩展和收藏 verify 明确不在本变更；Files 侧 favorite ref/purpose 已按接口就绪，但本变更验收只可做 Files 合同级测试，不得声称用户收藏/同步 v4 已交付。
6. G2 的 UI 合同/设计文档与 in-progress change 仍未包含群头像；Web owner 在实现前增补，不能用“G2 无头像”作为本变更 UI 不做或假头像的理由。
7. 旧 HTTP 客户端（非 WS）没有版本 gate；发布需同窗口升级所有客户端/网关/服务，残余风险写入验收报告。若 lead 要求 HTTP 层完全拒绝，需另行批准并设计 HTTP 版本 gate（与 Realtime/Collaboration 协调），不在本变更偷偷实现。
8. EXIF/方向元数据在原始图片中保留、缩略图重编码；病毒扫描/速率限制/配额/用户删除/回滚演练不在本变更；作为记录债务，不以假机制占用实现范围。
