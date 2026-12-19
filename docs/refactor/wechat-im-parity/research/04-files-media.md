# 04 文件/图片消息、Files 服务、对象存储与上传下载授权调研

日期：2026-12-16；分支：`refactor`；状态：**Phase 0 代码调研，未冻结表/接口/设计**。本调研只读 `research/repos/` 与现有规划/代码，未修改业务代码、依赖、OpenSpec、tasks 或配置；不启动/停止容器或数据库；不提交。

范围：文件元数据、对象/本地存储、上传模式、下载授权、消息附件引用与文件绑定、引用/孤儿清理与宽限、缩略图/预览、图片与群头像、失败补偿、删除/保留、内容安全边界，以及 Rust 对象存储适配候选选择。语音/视频消息、音视频通话、全文搜索、异步病毒扫描、多机房不在本轮（`wechat-im-parity-plan.md` 2.3）；其中病毒扫描按要求明确留作本轮的**非目标**，但不能因为它未做就降低下载授权和内容边界要求。

## 1. 证据约定与候选版本

所有路径与行号对应下列精确提交；引用时使用“项目 + 仓库内相对路径 + 行号”。表格内同一单元格首次写完整仓库相对路径，后续省略目录时承接该单元格前文的完整路径；提交仍以本表为准。候选为本任务点名的 6 个项目；另补 Tinode（`research/repos/chat`）和 Dendrite 两个本地仓库，仅用于填补“类型嗅探/引用计数去重”等证据缺口，不因此扩展实现范围。

| 项目 | 本调研用途 | HEAD | 备注 |
| --- | --- | --- | --- |
| Mattermost | 文件表/上传会话/权限下载/删除与缩略图 | `ce27e4da8945d784d206881b4c2b8a0807f8ec8b` | Go 单体，硬编码 `fileinfo` |
| Rocket.Chat | `uploads` 文档、UFS/S3、临时上传与消息 `files` 副本 | `ba1d9c409e0cdbcf538b7cc58ccf973ea3b0bbf9` | Meteor/Mongo，现代对象存储实现 |
| Synapse | 媒体仓库表/本地缓存/可插拔存储/权限边界反例 | `be65a8ec0195955c15fdb179c9158b187638e39a` | 该克隆截至 2023-12，尚无 Matrix 认证媒体端点；下载无鉴权，只能作为反例 |
| Zulip | Attachment M2M、上传/下载授权、未认领清理、头像分离 | `03386f8f584a1008ac816459200108138d2b923c` | Django，附件表在聊天库内 |
| OpenIM | 预签名/分片直传、对象哈希去重、对象元数据与清理 | `a101d85ec16cc21bec60005169725adc1ae5649a` | Go + Mongo；对象存储实现主要在附带/依赖的 `tools/s3`，本轮未找到针对上传链路的独立测试 |
| Stoat | Rust 生产级 `aws-sdk-s3` 文件服务、附件使用约束、GC | `a44d87cb1a37a8ddcda1469e4c5cd953fff9e566` | `revolt-files` + Autumn 服务；`aws-sdk-s3` 真实使用证据 |
| Tinode（扩展） | 魔数嗅探、上传失败补偿、`filemsglinks`/引用计数 | `fd8801cdea3f2984008b0cdf38a253060515ce04` | 仅用于填补缺口，不是本轮候选矩阵项目 |
| Dendrite（扩展） | 上传按哈希去重、内容类型检测邻接证据 | `084181332b5c364e2442d3c98522ad8848bc4d36` | 仅用于去重/嗅探对照 |

“至少 3 个真实代码证据”的态度：每项尽量列 ≥3 个项目。“客户端预签名直传”的本地证据只有 1 个项目，在 4.3 明确标缺口，不硬凑；分片/断点续传则有 Mattermost、OpenIM、Zulip（tusd）三个实现可对照。

## 2. 结论摘要与采用/拒绝

### 2.1 推荐结论

1. **Files 作为独立服务/独立事实 owner 成立。** Stoat 把文件字节、加密和对象存储放在独立 Autumn 服务（`crates/services/autumn/src/api.rs:36-64`、`crates/core/files/src/implementation/s3_impl.rs:17-45`），聊天 API 只存附件 ID/引用；Mattermost、Zulip、Synapse、Rocket.Chat 虽在单体内，但都有独立的文件记录/媒体仓库表与对象存储，文件字节不在消息正文里（Rocket.Chat/Stoat 会在消息中复制展示元数据，见 5.2 并拒绝）。现有计划已把 `File/UploadSession/FileReference` 判给 Files（`docs/refactor/complete-im-system-scope.md:50,80,93`）；本调研支持维持这一归属，而不是把文件塞进 Collaboration 或把 MinIO URL 存进消息。
2. **消息正文只保存文件 ID/业务引用，不保存文件元数据副本。** Mattermost 的 `posts.fileids` 只存 ID 数组（`server/public/model/post.go:170`），可作为正面参照；Rocket.Chat 在消息 `files` 中复制 `name/type/size/format/typeGroup`（`apps/meteor/server/meteor-methods/messages/sendFileMessage.ts:59-68`），Stoat 在消息中内嵌完整 `File` 对象（`crates/core/database/src/models/messages/model.rs:50-52`），均不照搬。文件显示名/大小/MIME/尺寸/缩略图由 Files 在读取时解析。
3. **本轮上传采用服务端代理的流式上传；客户端预签名直传不进入本轮；分片/断点续传可作为后续选项。** 六个候选中有五个（Mattermost、Rocket.Chat、Zulip、Synapse、Stoat）默认由服务端接收上传；只有 OpenIM 提供带分片签名的客户端预签名直传接口（`internal/rpc/third/s3.go:60-160`、`internal/api/router.go:243-253`）。分片/可续传有 Mattermost 的上传会话（offset/append）、OpenIM 的 multipart、Zulip 的 Uppy/Tus+tusd hooks 三个代码证据，但都会增加上传会话、鉴权边界、取消/续传/完成补偿和进程/服务依赖。当前最小文件消息闭环先用单请求代理流式上传；如后续要纳入分片，需另立 OpenSpec 并按 4.3 的证据设计。**预签名直传本地证据仅 OpenIM 1 个项目，直接不进入本轮设计**（见 4.3）。
4. **下载授权由业务 owner 在每次请求时判定，不使用“知道 media ID 就能下载”的能力化 URL。** 正面实现：Mattermost 按 channel 读权限 + creator/ABAC（`server/channels/api4/file.go:783-887`），Rocket.Chat 按 room/JWT/成员（`apps/meteor/server/lib/media/file-upload/lib/FileUpload.ts:469-552`），Zulip 按 owner/公开消息/消息接收者/频道订阅（`zerver/lib/attachments.py:111-220`）。反例：该版本 Synapse 下载端点无鉴权（`synapse/rest/media/download_resource.py:48-95`），Stoat 下载只查“已使用且未删除”而不查消息/服务器成员（`crates/services/autumn/src/api.rs:503-518,601-637`），Tinode 只查 API key + 登录用户（`server/hdl_files.go:79-102`）。Snowflake ID 是时间/机器/序列可预测的，**不能像随机 media_id 一样用不可猜测性替代授权**。
5. **不把 MinIO 暴露给客户端，也不把对象存储当元数据源。** 所有元数据必须在 Files 数据库；对象存储只存字节（Stoat 的 `FileHash` 在 DB 中，字节在 S3：`crates/core/database/src/models/file_hashes/model.rs:5-40`、`crates/core/files/src/implementation/s3_impl.rs:47-119`；OpenIM 的 `Object` 元数据在 Mongo、字节在 MinIO：`pkg/common/storage/model/object.go:21-30`、`config/minio.yml:1-10`）。非公开对象不设 public-read；下载通过 Files 受控接口流式返回或由 Files 在鉴权后内部代理。
6. **本轮不做重复上传去重。** Stoat（按 SHA-256 复用 `FileHash`）、OpenIM（`HashAlreadyExistsError` 复用对象 key，`internal/rpc/third/s3.go:65-85`）、Dendrite（按内容哈希作为 MediaID 去重，`mediaapi/routing/upload.go:141-190`）都证明去重可行，但它带来哈希泄露/存在性侧信道、对象引用计数、删除时机、加密/nonce、多用户共享配额等额外复杂度；Mattermost、Rocket.Chat、Zulip、Synapse 的消息附件不经内容去重。当前最小方案为“每次上传一个独立对象、对象 key 由 Files 生成、无跨用户复用”，与计划的“最小表/字段/复用优先”一致。
7. **引用生命周期采用 Files 拥有 `file_references`（从可信业务事件/受权内部调用维护）+ 宽限期清理；消息内容仍以 Collaboration 为唯一权威。** 参照 Zulip 的 `Attachment.messages` M2M + 未被任何 Message/ScheduledMessage/ArchivedMessage 引用且超过 5 周才删（`zerver/models/messages.py:773-811`、`zerver/lib/attachments.py:243-304`、管理命令默认 5 周：`zerver/management/commands/delete_old_unclaimed_attachments.py:17-74`），Stoat 的“未使用 >1h 标删 + 只有 hash 无引用时删对象”（`crates/daemons/crond/src/tasks/prune_dangling_files.rs`、`crates/daemons/crond/src/tasks/file_deletion.rs`），Tinode 的 `filemsglinks` + `usecount` + `FileDeleteUnused`（`server/db/postgres/adapter.go:571-584,3395-...`）。但 Files 不能把该引用表当消息权威：**消息是否可见/是否被撤回/用户是否在可见时间窗内，必须由 Collaboration 当次判定**；引用表只用于生命周期保护、GC 和定位候选上下文。
8. **摘要/预览与头像统一走 Files 的受控变体，不复制元数据。** 图片缩略图由 Files 生成并保存为派生对象/元数据；原本文件字节不放入 Postgres。头像不作为消息，但同样是 Files 按 purpose 管理的文件；群头像引用写入 Collaboration 的 rooms 资料字段（如 `avatar_file_id`），不复制 MIME/尺寸。现状：`g2-contacts-groups` 明确**不做“群头像上传”**（`openspec/changes/g2-contacts-groups/proposal.md:17`），因此“群头像”必须在 Wave 3 或单独的 OpenSpec 变更中显式加入，不能误以为 G2 已覆盖；本调研给出接入建议，不修改该变更。
9. **Rust 对象存储适配：`aws-sdk-s3` 是本地有生产代码证据的首选；`object_store` 是合理备选，但本地候选仓库没有使用它的实现。** Stoat 在 Rust 服务里用 `aws-sdk-s3`（workspace 版本 `1.46.0`，`Cargo.toml:110-111`；`crates/core/files/Cargo.toml:27-28`），显式支持自定义 endpoint 和 `force_path_style`（MinIO 常用），见 `s3_impl.rs:17-45`。`object_store` 的 AWS 后端也提供 MinIO 兼容 endpoint、multipart 和 SigV4 签名 URL（外部文档：<https://docs.rs/object_store/latest/src/object_store/aws/mod.rs.html>，非本地代码证据）。本轮**不加入任何依赖**，推荐在 Files 落地时比较编译体积/API 成熟度后再冻结；若坚持“本地项目真实使用证据优先”，选 `aws-sdk-s3`。

### 2.2 明确拒绝照搬

| 拒绝点 | 来源反例 | 理由（同步到 Syncwave 的约束） |
| --- | --- | --- |
| 下载只凭不可猜 ID/登录态 | Synapse 该版本、Stoat、Tinode、OpenIM 的 `AccessURL/ObjectRedirect` | Snowflake ID 可预测；必须按业务上下文授权，撤回/被移除/群解散即可失效 |
| 把文件元数据复制进消息 | Rocket.Chat `files`/attachments、Stoat 内嵌 `File` | 违反“消息/日志/文件表之间不复制权威数据”和跨服务 owner 边界；文件名/尺寸/MIME 会漂移 |
| 客户端直传 + 对象名由用户可控 | OpenIM 名称需以 `userId/` 开头（`internal/rpc/third/tool.go:43-60`），但 `AccessURL` 只按 name 解析（`internal/rpc/third/s3.go:163-186`） | 对象写权限、任意对象名、签名 URL 泄露与撤回语义复杂；本轮不做 |
| 不校验上传者归属就绑定附件 | Stoat Mongo `find_and_use_attachment` 只匹配 `tag` 与 `used_for` 不存在，不比较已有 `uploader_id`（`crates/core/database/src/models/files/ops/mongodb.rs:84-115`） | 知道文件 ID 的他人可把未使用文件“认领”到自己的消息；我们必须在 Files/消息发送前校验 owner + purpose + ready |
| `fileinfo` 存 post_id/channel_id 反规范化 + 直接指向消息 | Mattermost `FileInfo.PostId`/`ChannelId`（`server/public/model/file_info.go:58-69,432-462`） | 在本项目会变成跨服务字段；改用 Files 自己拥有的 `file_references` + 可信事件，不把 Collab 表结构写入 Files |
| 数据库存 mini preview 二进制 | Mattermost `fileinfo.minipreview bytea`（迁移 `server/channels/db/migrations/postgres/000047_create_file_info.up.sql:27-28`） | 不必要的 DB 膨胀/备份负担；缩略图是派生对象，存对象存储即可（除极小的纯函数内缓存） |
| 上传对象先落盘、DB 后写且仅靠手工 storage 扫描补偿 | Zulip 先 `store_message_attachment` 再 `create_attachment`（`zerver/lib/upload/__init__.py:296-332`），提供手工清理 5 分钟宽限（`zerver/management/commands/delete_old_unclaimed_attachments.py:76-100`） | 可学其“宽限 + 对账”思路，但本项目应先建上传记录/状态，再写对象，失败可定位 DB 行并用对象 key 清理 |
| 成员身份=可下载全部历史 | 仅按当前 room membership 的模型 | 现有 Collaboration 有 `join_seq` 历史下界、`messages.recalled_at` 等服务端规则（`syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:37-66,75-80`）；文件授权必须回到这些规则 |

## 3. 数据模型/表结构证据

以下行号均按 1 节提交。结构摘要用于比较，不复制别项目 DDL。

| 项目 | 文件元数据模型 | 观察与适配 |
| --- | --- | --- |
| Mattermost | `fileinfo` 建表：`server/channels/db/migrations/postgres/000047_create_file_info.up.sql:1-33`；模型：`server/public/model/file_info.go:58-85`；SQL 存取：`server/channels/store/sqlstore/file_info_store.go:432-561` | 单表存 `id/creatorid/postid/path/thumbnailpath/previewpath/name/extension/size/mimetype/width/height/haspreviewimage/minipreview/remoteid`；该建表迁移未声明 FK；`postid/deleteat/createat/updateat/extension` 等索引。`path` 是对象/文件系统路径，客户端不返回（`server/public/model/file_info.go:70-81`）。后期加了 `ChannelId` 反规范化（模型 62-66）。**复用思路**：元数据集中在 Files；**不照搬**：postid/channelid 与消息/房间耦合、DB 存 preview 字节 |
| Rocket.Chat | `packages/core-typings/src/IUpload.ts:5-66`；上传写入字段：`apps/meteor/server/api/v1/rooms.ts:1464-1478`；消息保存文件副本：`apps/meteor/server/meteor-methods/messages/sendFileMessage.ts:59-68` | `IUpload` 有 `_id/name/size/type/rid/userId/store/path/token/complete/uploading/progress/originalFileId/expiresAt/hashes/federation/encryption`，Mongo 文档形态；`rid`/`userId` 让文件直接绑定业务上下文。消息 `files` 会复制展示元数据（见 5 节），不照搬。可借鉴“临时上传有 `expiresAt` 并在确认消息后才算完成”（`apps/meteor/server/api/v1/rooms.ts:1450-1451,1478,1523`） |
| Zulip | `zerver/models/messages.py:715-825` | `Attachment`：`file_name`、`path_id`（**存储位置无关，唯一索引**）、`owner`(FK)、`realm`(FK)、`size`、`content_type`、`is_realm_public/is_web_public` 缓存、`messages` M2M、`scheduled_messages` M2M；`ImageAttachment` 存图片宽高/帧数/`thumbnail_metadata` JSON；`ArchivedAttachment` 是消息归档/保留的中间态，注释明确“第二步 `delete_old_unclaimed_attachments` 删除没有 message 的孤儿行和存储对象”（`messages.py:773-787`）。**适配**：Files 可借鉴 `path_id`→“文件 ID 与存储 key 分离”和“状态化保留”；不照搬 Django FK/M2M（跨服务）或把 `is_realm_public` 缓存进文件表（可见性应在 Collab）。 |
| Synapse | `synapse/storage/schema/main/full_schemas/72/full.sql.postgres:495-521,686-...`；存取：`synapse/storage/databases/main/media_repository.py:195-...` | `local_media_repository(media_id, media_type, media_length, created_ts, upload_name, user_id, quarantined_by, url_cache, last_access_ts, safe_from_quarantine)`；独立 `local_media_repository_thumbnails(media_id,width,height,type,method,length)`；远程有 `remote_media_cache` + thumbnails。**无跨表 FK，按 media_id 组合查询**；没有消息→文件引用表（消息只带 `mxc://` URL）。可借鉴分层（主表+缩略图表）和 quarantine/last_access；不照搬“无引用/无授权”的可见性模型。 |
| Stoat | `crates/core/database/src/models/files/model.rs:8-84`；`crates/core/database/src/models/file_hashes/model.rs:5-40` | `File`（`id, tag, filename, hash, uploaded_at, uploader_id, used_for, deleted, reported, metadata, content_type, size, message_id/user_id/server_id/object_id`）与 `FileHash`（`_id=sha256, processed_hash, bucket_id, path, iv, metadata, content_type, size`）分离。`used_for` 区分 Message/UserAvatar/ServerIcon/ChannelIcon/Emoji 等（`crates/core/database/src/models/files/model.rs:61-84`）。**强项**：字节对象与文件记录分离，便于去重/加密；**弱项**：文件记录仍带多种父 ID（历史遗留字段）且消息复制完整 `File`，我们只保留规范化引用。 |
| OpenIM | `pkg/common/storage/model/object.go:21-30`；`internal/rpc/third/s3.go:60-86,137-160` | `Object{Name, UserID, Hash, Engine, Key, Size, ContentType, Group, CreateTime}` 在 Mongo；对象 key 由哈希/分片控制器决定，完成后记录对象；`HashAlreadyExistsError` 复用已有对象 key。没有文件名、图片尺寸、缩略图字段（图片变体在存储控制器内按 query 延迟转码：`internal/rpc/third/s3.go:163-186`）；适合对照“对象元数据记录 ≠ 消息附件元数据”。 |
| Tinode（扩展） | `server/store/types/types.go:1425-1441`；PG 上传表/引用表：`server/db/postgres/adapter.go:571-584,3306-3346`；`FileDeleteUnused`：`:3395-...` | `fileuploads`（id、created/updated、userId、status、mime、size、etag、location）行在存储写入前创建、完成后更新；`filemsglinks(fileid,msgid,topic,userid)` 关联消息/主题/用户，并带 FK 与删除级联。其“上传先建档、成功才标完成、失败删档”的状态机值得借鉴；FK/级联在 Syncwave 改为应用事务+检查。 |

### 3.1 元数据表设计要点对比

- **元数据与字节分离**：所有项目都把“文件行/记录”与“字节对象key/path”分开；对象 key 多数由服务端生成（Synapse `random_string(24)`，`synapse/media/media_repository.py:326`；Stoat 按哈希做路径；Mattermost 用日期/channel/user 前缀）。Syncwave 应由 Files 生成 key，绝不由用户控制 path。
- **引用位置**：Mattermost 在文件表存 `post_id` 反指针（且 posts 也存 fileids）；Rocket.Chat 在上传文档存 `rid/userId` 且在消息里复制元数据；Zulip 用消息 M2M 关联表的同一 DB；Stoat 文件有 `used_for` 而消息也有文件对象副本；OpenIM 消息只带 URL，无服务端强引用。没有项目同时满足“跨服务/无 FK/消息仅 ID/Files 保护引用”这四个目标，Syncwave 需要自己的 `file_references` 最小模型。
- **无外键适配**：本项目的 owner/作用域是 BIGINT 无 FK。完整性靠本服务事务、状态机、幂等事件处理、唯一约束、受权内部 API、清理/孤儿检查测试来保证。任何“照搬 Zulip/Tinode 的 FK 级联”的想法都要改为 Files 自身事务 + 业务 owner 当次授权。

## 4. 存储与上传模式

### 4.1 对象存储/本地存储实现

| 项目 | 证据 | 观察 |
| --- | --- | --- |
| Mattermost | `server/platform/shared/filestore/localstore.go`、`server/platform/shared/filestore/s3store.go:261-302,519-556,858-875`；`server/channels/app/file.go:55-59,808-839,1023-1036` | 同时支持本地与 S3，通过统一 FileBackend；应用依赖接口而非对象存储 SDK。S3 普通读写由后端流式 Get/Put，公开链接才用 `PresignedGetObject`（`server/platform/shared/filestore/s3store.go:858-875`）。下载权限由 app/API 判定，S3 不作为授权层。路径由日期/team/channel/user/fileId 组成（`server/channels/app/file.go:1084-1099`）。 |
| Rocket.Chat | `apps/meteor/server/lib/media/file-upload/ufs/AmazonS3/server.ts:5-12,58-...`，`apps/meteor/server/lib/media/file-upload/config/AmazonS3.ts:15-32,69-127`；UFS 本地/GridFS：`apps/meteor/server/ufs/ufs-local.ts`、`apps/meteor/server/ufs/ufs-gridfs.ts` | 现代 S3 实现用 `@aws-sdk/client-s3` + `lib-storage Upload` + `s3-request-presigner`；配置支持自定义 endpoint（BucketURL）和 `forcePathStyle`（MinIO）。下载默认拿到短期签名 URL 后由应用重定向或代理（`apps/meteor/server/lib/media/file-upload/config/AmazonS3.ts:15-32`），说明“对象存储只存字节，下载入口可在应用层做鉴权/代理”。 |
| Zulip | `zerver/lib/upload/__init__.py:196-207,213-232`；`zerver/lib/upload/s3.py:131-169,240-...`；`zerver/views/upload.py:83-138,362-377` | 以配置选择 LocalUploadBackend 或 S3UploadBackend；S3 使用独立 uploads/avatar/export bucket；下载时用 `generate_presigned_url`（短时）并经 nginx 内部重定向或 redirect。S3 资源需要由应用层保证 `Content-Disposition`；不把 S3 当作公开 CDN。 |
| Synapse | `synapse/media/storage_provider.py:35-62,131-175`；`synapse/media/media_storage.py:55-...`；`synapse/config/repository.py:127-...` | 核心是本地媒体缓存 + `MediaStorage` 多 provider，内置 FileStorageProviderBackend（只做文件复制备份），S3 由模块 provider 接入，该版本核心不内置 S3。可借鉴“缓存/主存储抽象 + provider 可插拔”，但本轮只需一个真实 MinIO 适配器，避免抽象过度。 |
| Stoat | `crates/core/files/src/implementation/s3_impl.rs:17-45,47-119`；`crates/core/files/Cargo.toml:27-28` | 真实 Rust 生产使用 `aws-config`/`aws-sdk-s3`；`endpoint_url` + `force_path_style` 支持 MinIO；字节用 AES-GCM 在客户端侧应用加密后 put，DB 只存 bucket/path/iv 与元数据。下载先经服务端取对象再解密。可借鉴“服务端作为对象存储唯一客户端”。 |
| OpenIM | `config/minio.yml:1-10`；`pkg/common/config/config.go:71-80`；`internal/rpc/third/third.go:89-92` | MinIO 配置含内/外地址、bucket、accessKey/secret、`publicRead:false`；对象存储通过 openimsdk/tools 的 S3 接口和 Redis 缓存/对象控制器封装。API 层直接暴露预签名上传/访问 URL，说明对象存储入口并不天然安全，需要网关授权。 |

### 4.2 上传模式

| 模式/项目 | 证据 | 观察 |
| --- | --- | --- |
| 代理上传（Mattermost） | `server/channels/api4/file.go:99-152`（multipart/simple POST）、`155-219`（simple 上传）；`server/channels/app/upload.go:131-170`（上传会话）、`195-239`（offset 校验/锁/追加）；`server/channels/app/file.go:811-839`（声明与实际大小双重检查） | 单请求/分块上传都可走服务端；上传会话表 `uploadsessions(id,type,createat,userid,channelid,filename,path,filesize,fileoffset,remoteid,reqfileid)`（`server/channels/db/migrations/postgres/000041_create_upload_sessions.up.sql:1-15`）。并发同一 session 有进程内锁 + offset 比对（仅单实例内存锁，不是跨实例锁）。可借鉴两级大小检查与分块语义，但本轮用单请求近似即可；不要照搬内存锁做分布式并发控制。 |
| 代理上传 + 临时确认（Rocket.Chat） | `apps/meteor/server/api/v1/rooms.ts:1427-1486`（`rooms.media/:rid`，multipart，最大大小，`expiresAt=now+24h`）、`:1488-1529`（`rooms.mediaConfirm` 发文件消息后 `confirmTemporaryFile`）；`apps/meteor/server/cron/temporaryUploadsCleanup.ts:6-16` | 先 `authRequired + canAccessRoom`，再解析 multipart（受 `FileUpload_MaxFileSize` 限制），上传文件记录后 24h 内要确认，否则定时清理。失败补偿靠到期清理，成功补偿靠“发送文件消息成功才 confirm”。这是“上传意图/临时态”的简洁实现。 |
| 代理上传（Zulip） | `zerver/views/upload.py:457-491`（单文件、realm 上限、quota）；`zerver/lib/upload/__init__.py:296-332`（写对象 + 建 Attachment 同一 Django 事务） | 单文件 multipart；先写存储后写 DB；在事务内调用存储外部 I/O（与 Syncwave“事务内无外部网络调用”冲突）。其清理/对账机制弥补孤儿（见 6 节）。**不照搬**这个顺序；保留“大小/配额两道校验”和“上传后事件”的思路。 |
| 代理上传/异步两步（Synapse） | `synapse/rest/media/upload_resource.py:36-105,119-166`；`synapse/media/media_repository.py:194-265,305-348` | 普通上传需登录、检查 `Content-Length <= max_upload_size`；异步上传先创建 media ID（随机 24 位），后续 PUT 内容时校验创建者、未过期、避免覆盖（`verify_can_upload`）。pending 限制 `max_pending_media_uploads=5`、`unused_expiration_time=24h`（`synapse/config/repository.py:130-149`）。适合借鉴“先建意图再写入”的补偿语义，但其 ID 不能用于授权（随机性不是权限）。 |
| 代理上传（Stoat） | `crates/services/autumn/src/api.rs:36-64,183-224`（认证 User extractor、Axum body limit、大小上下限、读入内存）；`:224-347`（sha256、类型/尺寸检查、去重、EXIF/扫描、上传 S3、写 File 记录） | 文件读入内存并做解码/哈希/病毒扫描；不适合大文件，但体现了“服务端校验后再进入对象存储”。S3 由内部 SDK 写；不向客户端暴露对象存储凭据。 |
| 预签名分片直传（OpenIM） | `internal/rpc/third/s3.go:60-160`（`InitiateMultipartUpload`/`AuthSign`/`CompleteMultipartUpload`，返回分片签名）；`internal/api/router.go:243-253`；`pkg/common/storage/controller/s3.go:35-58` | 客户端按分片拿签名 URL 直传对象存储，最后服务端完成 multipart 并记录 `Object`；哈希相同直接复用已有对象 key。**本地仅此 1 个项目有完整直传证据**；此模式的授权边界、取消 multipart 清理、对象 key 策略都未在 syncwave 验证，本轮不采用。 |
| 代理上传（Tinode，扩展） | `server/hdl_files.go:262-349` | multipart 上传，512 字节 `http.DetectContentType` 魔数嗅探，失败回退到白名单内客户端 MIME；先 `FileStartUpload` 建行，上传后 `FileFinishUpload`，失败时 best-effort `Delete` 存储对象；返回 `expires` 给未绑定文件（当 `mediaGcPeriod>0`）。**这个“DB 先建、成功才完成、失败删对象”的顺序比 Zulip 更适合 Syncwave。** |
| 客户端分片/可续传（Zulip） | 客户端 `web/src/upload.ts:475-510`（Uppy + `@uppy/tus`，endpoint `/api/v1/tus/`，tus 指纹/断点恢复）；服务端 `zerver/views/tusd.py:101-136`（pre-create 钩子：认证、realm 大小/配额、生成 path 并修改上传 ID）、`:139-228`（pre-finish 钩子：建 Attachment、S3 copy/StorageClass、Content-Disposition）；`puppet/zulip/manifests/tusd.pp`；测试 `zerver/tests/test_tusd.py:139-310` | 这是完整的分片/可续传实现，但依赖外部 tusd 进程与钩子；pre-create/pre-finish 把认证、配额和最终 Attachment 创建与 tusd 生命周期衔接。可借鉴“上传钩子校验 + 完成后建正式记录”；本轮不引入 tusd/第二个服务进程，保留为后续选项。 |

### 4.3 上传模式结论与缺口

- **本轮选择**：服务端代理、单请求流式上传；内部先建立 `files(state=uploading)` 行（或其等价上传意图），获取服务端生成的 file ID，流式写入 MinIO，再做大小/魔数/图片解码校验与缩略图生成，最后条件更新为 `ready`；任何失败删除对象与/或保留上传态由宽限清理（见 6 节）。客户端只拿到 `file_id`+必要展示元数据，不拿对象 key、bucket、S3 endpoint 或预签名 URL。
- **3 项目证据情况**：代理/服务端上传有 Mattermost、Rocket.Chat、Zulip、Synapse、Stoat、Tinode（≥3）；**客户端预签名直传完整实现只有 OpenIM（1 个）**，直接不进入本轮；**客户端分片/可续传有 Mattermost（upload session offset/append）、OpenIM（multipart）、Zulip（Uppy/Tus + tusd hooks），共 3 个**，证据门禁已满足，但因需要额外上传会话/进程/协议，单请求代理已足以闭合本轮文件消息，是否纳入由 lead 在 Wave 3 范围中明确（不作为本轮必需能力）。

## 5. 下载授权、消息引用与文件绑定

### 5.1 下载授权证据

| 项目 | 代码证据 | 行为/边界 |
| --- | --- | --- |
| Mattermost | 路由全部 `APISessionRequired`，无 DELETE 单文件路由（`server/channels/api4/file.go:55-68`）；`getFile`：按 `ChannelId` 取频道、`requireChannelReadAccess`，creator 特例（`fileInfo.CreatorId == userId` 且非 scoped 时可不要求 read permission），已删除文件默认按不存在处理，ABAC 检查，插件拒绝，最后流式 `WriteFileResponse`（`server/channels/api4/file.go:783-887`）；公开链接另需 `EnablePublicLink`、存在 Post、访问权限与 ABAC（`:964-1027`），链接含签名 salt（`server/channels/app/file.go:600-609`） | 正例：文件授权回到业务上下文（频道读取/ABAC），下载由服务端读对象存储并输出。注意：**上传者在非成员状态下仍可读自己的文件**（creator 特例）；对“被移除后能否读已发文件”必须明确产品策略，不照搬。公开链接是显式管理员特性，默认不应在我们系统开放。 |
| Rocket.Chat | `/file-upload/:fileId/:fileName` 路由：`apps/meteor/server/lib/media/file-upload/lib/requests.ts:25-67`；鉴权 `apps/meteor/server/lib/media/file-upload/lib/FileUpload.ts:469-552`；S3 重定向/代理 `apps/meteor/server/lib/media/file-upload/config/AmazonS3.ts:15-32`；上传确认/删除权限见 5.2、6 节 | 鉴权路径：`FileUpload_ProtectFiles` 关闭则全放行；否则支持 room token/JWT（校验 `fileId`+`rid`）或登录用户 + room 成员设置（`FileUpload_Restrict_to_room_members`/`FileUpload_Restrict_to_users_who_can_access_room`）。响应设 `Content-Security-Policy: default-src 'none'`；文件不存在 404、未授权 403。S3 情况默认 302 到较短时签名 URL（或 `FileUpload_S3_Proxy_*` 逆代理）。**JWT 校验 `fileId/rid` 但 JWT 有效期内仍能取到文件**，撤权后依赖过期时间，我们不采用这种授权。 |
| Zulip | `zerver/views/upload.py:252-291`（按 `validate_attachment_request`，文件不存在/未授权分别为 404/403）；`:293-377`（缩略图/原文件流式返回）；`zerver/lib/attachments.py:111-220`（owner、realm-public、UserMessage DM、频道订阅等条件）；`zerver/views/upload.py:383-410`（带签名的临时未登录 URL） | 正例：授权条件以“附件所属消息/频道订阅/历史”为准，owner 永远可读；web-public 读者走单独 spectator 规则。S3 下载由应用校验后产生短时签名，生产用 nginx internal redirect 避免把签名 URL 暴露给浏览器（`zerver/views/upload.py:113-138`）；未登录直链要显式 `url_only` 且用带盐时间戳 token（`:383-410`）。可借鉴其消息级授权判断；**注意** owner 永久可读自身上传会导致被移出群后仍能下载已发文件，权限语义需我们冻结。 |
| Synapse（反例） | `synapse/rest/media/download_resource.py:48-95` | 该版本下载只校验 server name/media ID，无用户鉴权；客户端 HTTP 头和 CSP sandbox 有设置（60-72 行），但“媒体 ID 不可猜”就是安全边界。上传有鉴权（`upload_resource.py:98-105`），下载没有。**明确拒绝这种模型**；Matrix 后续认证媒体（MSC3916）已修正，但该克隆没有，不据此设计。 |
| Stoat（反例/有限） | `crates/services/autumn/src/api.rs:503-518`（preview 必须 `used_for` 且未删除）、`:601-637`（原文件同样）、`:643-697`（管理/审核 token 才能取 mod 版本） | 有“仅已附着、未删除”的内容状态校验，但没有消息/频道/成员上下文授权。附件上传要求登录（`user: User`），下载不强制登录；其安全性依赖随机 ID + 不公开 URL。我们拒绝把 Snowflake/可猜 ID 当授权，且当前范围需要“被移除/群解散/撤回”实时失效。 |
| OpenIM（反例） | `internal/rpc/third/s3.go:163-186`（`AccessURL` 按 name 生成短期 URL/可选图片参数）；`internal/api/third.go:122-158`（`ObjectRedirect` 取 name 并 302）；`internal/rpc/third/tool.go:43-60`（上传名需 `opUserID/` 前缀，管理员例外） | 上传命名空间有约束，但读取按对象 name 解析，管理/读取权限边界不在该 handler 内完整出现；URL 重定向后变成对象存储直链，撤销困难。适合作为“为什么不让客户端直接拿对象存储 URL”的反例。 |
| Tinode（补充） | `server/hdl_files.go:79-102,139-162`（API key + 用户认证后可下载，无消息/主题上下文校验） | 仅用户级鉴权；安全边界主要由不可猜 ID/API key 承担。只能借鉴内容嗅探与强制下载头。 |

### 5.2 消息附件引用与绑定

| 项目 | 证据 | 观察 |
| --- | --- | --- |
| Mattermost | `posts.fileids` 列：`server/channels/db/migrations/postgres/000020_create_posts.up.sql:18`；`Post.FileIds` 模型：`server/public/model/post.go:170`；发送时 `attachFileIDsToPost`：`server/channels/app/post.go:632-662`；SQL 绑定条件：`server/channels/store/sqlstore/file_info_store.go:432-462`（`WHERE Id=? AND PostId='' AND (CreatorId=? OR CreatorId='nouser')`） | **消息只存文件 ID 数组**；绑定要求文件尚无 post 且上传者=发送者（或特殊系统 owner），失败即“覆盖/不允许”。文件行同时持有 PostId（反指针），所以删除消息可按 post 找到文件（`DeleteForPost`，`server/channels/store/sqlstore/file_info_store.go:484-495`）。优点：强所有权绑定、无需客户端声明；缺点：文件表与消息表同库/同服务，存在双向引用，跨服务不能复制。Syncwave 采用 Files 的 `file_references` + 受权绑定校验，复制其“只允许 owner 且未绑定”规则。 |
| Rocket.Chat | `apps/meteor/server/meteor-methods/messages/sendFileMessage.ts:32-161`（先 `findOneByIdAndUserIdAndRoomId` 校验 File 属于该用户和房间，再构造消息的 `files` 数组并复制 `name/type/size/format/typeGroup`、附件 URL/尺寸，甚至生成/上传缩略图子上传记录：`:89-117`）；`packages/core-typings/src/IMessage/IMessage.ts:201-202` | 所有权+房间校验很好；但**消息里复制展示元数据和缩略图 URL**，且缩略图作为 child upload 记录保存（`uploadImageThumbnail`，`apps/meteor/server/lib/media/file-upload/lib/FileUpload.ts:337-357`）。可借鉴校验 SQL 语义；拒绝元数据副本。 |
| Zulip | `zerver/actions/uploads.py:29-85`（`do_claim_attachments`：先 `validate_attachment_request` 检查发送者能否使用该 path，再 `claim_attachment` 加 M2M 并设公开缓存）；`:112-147`（编辑消息时重新计算附件 M2M 并处理 detached）；`zerver/lib/attachments.py:111-220`；`zerver/models/messages.py:794-811` | 消息 markdown 含 `/user_uploads/...` URL（不是结构化文件 ID）；文档/消息与附件在 DB 中通过 M2M 绑定；发送时校验上传者/可见性，未通过的文件不会被 claim；编辑/删除消息可重新计算引用。可借鉴“发送时校验 + 引用变更/删除时重新计算”的思路；不照搬消息内容里存 URL、同一 DB M2M/FK 和每消息渲染时再找附件。 |
| Synapse | `synapse/media/media_repository.py:305-348`（上传返回 `MXCUri`）；RoomAvatar 事件常量 `synapse/api/constants.py:106`；profiles 表 `avatar_url text` (`synapse/storage/schema/main/full_schemas/72/full.sql.postgres:567-571`) | 消息/事件只携带 `mxc://server/media_id` 引用，由 media repo 保存元数据；Room avatar 是 `m.room.avatar` 状态事件中的 MXC URL；用户 avatar 是 profile 的 `avatar_url`。**只存引用**最贴近我们“消息只存文件 ID”的方向；但其媒体下载不做业务授权（见 5.1），所以我们需要补上业务授权，而不能只复制其引用模型。 |
| Stoat | 消息模型 `attachments: Option<Vec<File>>`（`crates/core/database/src/models/messages/model.rs:50-52`）；发送时 `File::use_attachment` 逐项处理（`:595-624`）；模型绑定 `File::use_attachment`（`crates/core/database/src/models/files/model.rs:93-109`）；Mongo 实现只检查 `tag`+`used_for` 不存在（`crates/core/database/src/models/files/ops/mongodb.rs:84-115`）；消息删除标附件 deleted（`crates/core/database/src/models/messages/model.rs:1043-1053`） | 发送消息要求频道 `UploadFiles` 权限（`crates/delta/src/routes/channels/message_send.rs:59-61`），但绑定查询**没有校验上传者**，存在把别人上传但未使用的文件绑定到自己的消息的风险；消息还内嵌完整 `File` 对象。拒绝照搬；保留“文件只能被使用一次、删除消息标记附件删除”的思想。 |
| OpenIM | 消息模型 `MsgDataModel{ContentType, Content, ...}`（`pkg/common/storage/model/msg.go:54-75`）；无文件实体绑定逻辑可见 | 文件 URL/JSON 放在消息 Content 字符串里，由客户端提供；服务端 API 只接收消息数据，消息与对象存储之间没有所有权校验链路（本次搜索范围内）。这意味着对象 URL 可被伪造/替换、删除无引用联动。拒绝这种“信任客户端附件 URL”的模型。 |
| Tinode（扩展） | 消息 `Attachments []string`（`server/datamodel.go:328`）；`filemsglinks` 表（`server/db/postgres/adapter.go:571-584`）；绑定结构见 `server/db/common/attachments.go:12-40` | 用 URL 列表 + DB 关联表（消息/主题/用户），文件名/链接有 usecount 保护；关联表带 FK（Syncwave 改应用事务）。绑定合法性未在该公共 helper 中重新核验 owner（需调用方或存储层约束）；不据此设计授权。 |

### 5.3 对“消息里只保存文件 ID”的适配结论

- 当前 `messages` 已有 `content_type text` / `content text`（`syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:70-80`）；本轮文件消息可新增 `content_type='file'` 或 `image`（具体业务分类待冻结），**`content` 只放文件 ID 列表/必要业务引用**，不放文件名、大小、MIME、尺寸、对象 key、URL、缩略图。8KiB 的 content 上限足够放少量 file ID（当前 `messages_content_size <= 8192` 约束在 `0001_collaboration_init.sql:90-92`）。同时可保留现有 `request_hash` 对 `content_type+content` 的幂等语义（`services/collaboration/src/service.rs:1259-1264,1291-1310`）：重试发送同一 `client_msg_id` 且文件 ID 相同，仍命中已存在 ACK；不因文件元数据变化而变化。
- **内容类型/业务分类**：文件通常有 `kind/image` 的分类，建议由 Files 的 `purpose`/sniffed MIME 决定展示，不在消息里复制 MIME；但消息渲染需要知道“是图片还是文件”才能决定下载/预览入口。可选方案：消息 content_type 使用 `file`，由 Files 元数据决定；或消息 content_type 使用 `image`/`file` 作为业务语义。二者需在设计冻结前选一；推荐只保留 `file` 这一种稳定消息类型 + Files 的 `content_type` 判断展示，减少消息类型组合与同步分支（**待冻结**，见 11 节问题）。
- 当前发送路径只接受 `text/plain`（`service.rs:1259-1260`），新类型必须通过独立 OpenSpec 变更实施；此次不得改代码。
- 一次上传是否只能使用一次：本轮推荐**一个文件至多绑定一个消息（发送重试复用同一消息）**，以简化引用表和权限；多文件消息由多个独立上传组成。若允许消息转发/复制图片，需要单独设计（复制对象/新文件记录，或允许同一对象多引用）。贴纸/emoji 属于公共素材，走另一 purpose 和授权路径，不能复用消息文件语义。

## 6. 清理、宽限、引用计数与失败补偿

| 机制/项目 | 代码证据 | 行为与启示 |
| --- | --- | --- |
| Zulip 未认领清理 | `zerver/models/messages.py:773-787`（ArchivedAttachment 说明）；`zerver/lib/attachments.py:243-304`（`get_old_unclaimed_attachments`：未被 Message/ScheduledMessage/ArchivedMessage 引用且旧于 N 周）；`zerver/actions/uploads.py:88-109`（事务内删除）；管理命令 `zerver/management/commands/delete_old_unclaimed_attachments.py:17-100`（默认 5 周、`--for-real`、`--clean-up-storage` 且 storage 清理给 5 分钟宽限） | 清理条件以“**数据库无消息/计划消息/归档消息引用**”为准；对存储中多出来的对象也提供全量对账（存储先写、DB 后写，因此留 5 分钟宽限；`zerver/management/commands/delete_old_unclaimed_attachments.py:76-100`）。**采用**：宽限 + 存储对账；**不采用**：先写对象后写 DB 的失败窗口、5 周的具体数值（需冻结）、DB 外 FK。若 Files 要自建引用表，即照此逻辑。“未认领”与“消息被删后释放”都要进同一条 GC 规则。 |
| Stoat 失效对象/哈希引用 | `crates/daemons/crond/src/tasks/prune_dangling_files.rs`（每 60s，未附着且 `uploaded_at` 超过 1h 标删）；`crates/daemons/crond/src/tasks/file_deletion.rs`（每 60s，取已标删 File，查同 hash 引用计数 <=1 才删 S3 对象并删 FileHash，再删 File 记录）；消息删除标附件 deleted（`crates/core/database/src/models/messages/model.rs:1043-1053`） | **引用计数 + 异步 GC** 的完整例子：对象按 hash 共享时，只有当没有 File 记录引用该 hash 才删字节对象。我们不采用 hash 去重，但需要“File 行保护 FileReference / 共享对象保护”的同类考虑。其 `count_file_hash_references` 也说明引用计数需要数据库查询而非仅内存。 |
| OpenIM 过期对象 | `internal/rpc/third/s3.go:291-329`（`DeleteOutdatedData`：管理员才能触发；按过期时间找 Object，删除 Object 记录/缓存后按 key 统计 `GetKeyCount`，为 0 才 `DeleteObject`） | 参考：对象字节删除以 DB 引用计数为前提，且清理动作由管理员/运维触发而非用户请求；hash 去重下需要“删记录→看计数→删对象”的顺序。Syncwave 不做去重时，仍应“先删除/释放引用，再宽限后删对象”。 |
| Tinode 引用与上传失败 | `filemsglinks` + `FileDeleteUnused`（`server/db/postgres/adapter.go:3395-...` 左连接引用表，删除无引用且旧于 cutoff 的文件，限制批量）；`FileFinishUpload(success=false)` 删除文件记录（`server/db/postgres/adapter.go:3324-...`）；上传失败 best-effort 删除对象（`server/hdl_files.go:325-343`）；返回 `expires` 提示未绑定文件的生命周期（`:343-347`） | **DB 先建、上传成功才完成** + 失败清理 + 定时无引用 GC。可借鉴状态机顺序和批量清理；其 `filemsglinks` 的 FK 级联与随机 ID 授权不照搬。 |
| Mattermost 软删/永久删 | `DeleteForPost` 只设 `DeleteAt`（`server/channels/store/sqlstore/file_info_store.go:484-515`）；`getFile` 对 `DeleteAt!=0` 默认 404（`server/channels/api4/file.go:836-844`）；`PermanentDeleteFilesByPost` 先删存储对象（含 preview/thumbnail），再 DB 永久删（`server/channels/app/file.go:1755-1834`）；`PermanentDeleteBatch` 按创建时间批量永久删（`server/channels/store/sqlstore/file_info_store.go:532-545`）；没有单文件 DELETE API（`server/channels/api4/file.go:55-68`） | 软删立即使下载不可用；字节清理与 DB 删除分开，且清理按消息级/数据溢出/批量策略触发，不是用户任意调用。**采用**：立即逻辑失效 + 延迟物理删除；**不采用**：用户独立硬删已绑定文件；Mattermost 的数据泄漏清理需要两步且可能留下部分失败（`server/channels/app/file.go:1781-1803` 返回错误），我们应有可重试/对账的清理记录或幂等重跑。 |
| Rocket.Chat | `uploads.delete` 需 `Upload.canDeleteFile`（`apps/meteor/server/api/v1/uploads.ts:39-93`；`apps/meteor/server/services/upload/service.ts:60-95`：有 message 时按“能否删除该消息”判断；无 message 时确认/未确认区分）；删除消息时先把文件 `_hidden=true` 再按条件删除（`apps/meteor/server/lib/messages/deleteMessage.ts:53-77`）；临时上传 24h 过期 + 每小时清理（`apps/meteor/server/api/v1/rooms.ts:1450-1451`、`apps/meteor/server/cron/temporaryUploadsCleanup.ts`） | 权限复用消息删除权，不另造“文件管理员”；硬删除派生缩略图（逐步返回成功，后续失败只记录）。可借鉴“删除权限与消息权限一致”“派生文件一起清理”；拒绝把“能删消息=可无条件硬删共享文件”的复杂性照搬（我们建议单引用）。 |
| Synapse 保留 | 媒体保留配置（`synapse/config/repository.py:143-149`）；`_apply_media_retention_rules` 按 last_access 时间删 remote/local（`synapse/media/media_repository.py:1097-1136`）；`delete_old_local_media` 支持 `keep_profiles=True` 保护用户/房间头像（`:1186-1217`）；`_remove_local_media_from_disk` 删除文件/缩略图/DB（`:1219-...`）；pending 24h 过期（`verify_can_upload`：`:232-265`、config `:143-148`） | 基于“最后访问”的保留策略，而不是基于“消息引用”；因此需要 `last_access_ts`（写放大、下载更新）且可能删除仍被消息引用但长期未访问的文件。对被移出/撤回授权也无效。**采用**其“profile/avatar 可被保留策略豁免”的思路（我们的文件通过引用表保护）；不采用 last_access 作为消息文件保留的主要依据。 |
| Zulip 上传与 DB 写入顺序 | `zerver/lib/upload/__init__.py:296-332`（对象存储写入 + Attachment 行同一 transaction），以及第 6 节清理命令的存储对账 5 分钟宽限 | 若对象已写入而 DB 事务失败，会留下孤儿；只有管理命令全量扫描才能最终清除。Syncwave 应反序：先创建 Files 行并持久化，再写对象，失败用该行清理；同时保留定期存储对账。引用证据：Zulip 命令 `clean_attachment_upload_backend` 明确说明“先上传到存储、后建 DB 行，所以要给最近文件宽限”（`zerver/management/commands/delete_old_unclaimed_attachments.py:89-93`）。 |

### 6.1 推荐的生命周期模型（待冻结）

- 状态：`uploading → ready`（写入/校验/缩略图成功后的条件更新）。删除不是用户请求态，而是“业务撤权/解除引用 + GC 宽限”；对象的物理删除由 Files 的条件化清理任务完成。
- `files.updated_at` 在以下时点更新：上传完成、校验租约、引用新增/释放、头像替换等；GC 以 `updated_at < now - grace` 为必要条件。
- `file_references` 由 Files 拥有，从可信业务事件/受权内部调用幂等写入（`INSERT ... ON CONFLICT DO NOTHING`）；删除用 `(ref_type, ref_id)` 精确删除。**它不是可见性授权依据**，只是保护文件和定位候选上下文。
- 权限撤销（撤回、移除成员、解散群、替换头像）先在业务服务中生效（授权查询即时拒绝），随后 Files 收到事件解除引用并进入 GC 宽限。用户下载失败从“业务服务拒绝”获得，不依赖 Files 的清理速度。
- 未绑定上传的宽限建议 ≥ 一次发送周期/重试窗口（Zulip 5 周太保守，Stoat 1h 过短，Synapse pending 24h、Rocket.Chat 24h 是合适区间；具体值留待验收预算冻结）。建议区分“从未绑定”与“引用被释放”的宽限（当前模型用同一个 `updated_at` + 同一 TTL 可能足够；若要不同，加一个时间戳/状态字段，但需先证明确有必要）。删除/群解散等保留策略需明确保留期或法律要求；本轮不做合规保留。
- **上传/发送校验与事件之间的竞态**：消息发送前由 Collaboration 调 Files 内部校验（owner/purpose/ready），Files 应更新 `updated_at` 作为校验租约，且宽限显著大于事件消费延迟；否则可能出现“校验通过→GC 删除→消息提交引用已删文件”的窗口。GC 前置条件还包括对象存在性/记录的最终检查；若发现异常，不静默删，记录并告警/进入人工对账。
- **存储对账**：定期列出 `files/` 前缀对象与 DB `ready/uploading` 记录对比；对象无 DB 行且超过宽限可删（这能清掉异常/旧版本残留），DB 行无对象应标记/告警而不是假装成功；两者都只针对 Files 管理的前缀，不能碰 bucket 其他对象。
- **物理删除顺序**：先删除/释放引用（或确认无引用），再删对象，最后删文件行（或先将行置为待删并保留最小 tombstone 以支持幂等/审计，是否保留由设计决定）。如果删对象成功但 DB 更新失败，需要幂等重试；如果删 DB 行成功但对象未删，则变成对账可发现的孤儿对象。不要用跨系统事务来假装原子性。

## 7. 缩略图、预览、图片与群头像

### 7.1 缩略图/预览

| 项目 | 代码证据 | 观察 |
| --- | --- | --- |
| Mattermost | 上传时设置 `thumbnailpath`/`previewpath`（`server/channels/app/file.go:1090-1099`）；`generateThumbnailImage`/`generatePreviewImage`/`generateMiniPreview`（`:1153-1276`）；`getFileThumbnail` 路由（`server/channels/api4/file.go:894-...`）；`getFilePreview`（`:1029-...`）；`FileInfo` 的 preview 字段（`server/public/model/file_info.go:70-80`） | 派生对象与原始对象都用文件系统/S3 key，元数据中有路径与 `haspreviewimage`；mini preview 直接存 DB（我们不采用）。GIF 处理有动画帧判断（`server/channels/app/file_info.go:41-55`）。下载缩略图同样走 channel 权限。 |
| Rocket.Chat | `createImageThumbnail`/`resizeImagePreview`/`uploadImageThumbnail`（`apps/meteor/server/lib/media/file-upload/lib/FileUpload.ts:277-357`）；缩略图在发送文件消息时生成并作为 child Upload（`apps/meteor/server/meteor-methods/messages/sendFileMessage.ts:87-121`）；sharp 处理 GIF/SVG（`:316-331`） | 缩略图是独立上传记录（`originalFileId`、`typeGroup:'thumb'`），不是文件行字段；大小/是否生成由设置控制。优点是复用下载/清理流水线；缺点是元数据和缩略图耦合在发送链路且消息复制 URL。我们建议在 Files 内生成派生对象，不复制到消息。 |
| Zulip | `ImageAttachment` 模型（`zerver/models/messages.py:715-726`）；`ensure_thumbnails`（`zerver/worker/thumbnail.py` 文件）；按需/懒生成并 `select_for_update` 防并发（`zerver/views/upload.py:293-352`）；`ImageAttachment` 行缺失就不提供缩略图 | 缩略图元数据独立成表，主文件不存在/损坏可删除 ImageAttachment 行；按请求按需生成并加行锁，后台 worker 也保证一致。可借鉴“缩略图元数据与主文件分离、按需生成”；是否同步生成待我们冻结。 |
| Synapse | 缩略图表 `local_media_repository_thumbnails`（`synapse/storage/schema/main/full_schemas/72/full.sql.postgres:507-514`）；`_generate_thumbnails`（`synapse/media/media_repository.py:922`）；`thumbnailer.py` 图像缩放/裁剪；`ThumbnailResource`（`synapse/rest/media/thumbnail_resource.py:44-...`，动态生成+行锁概念） | 上传后生成缩略图，失败只记录日志（`synapse/media/media_repository.py:343-346` 等）；`dynamic_thumbnails` 控制按需生成。与 Zulip 类似：缩略图是派生数据，不阻塞原文件可用；但缩略图元数据在独立表。 |
| Stoat | `create_thumbnail`（`crates/core/files/src/implementation/media_impl.rs:231`）；`fetch_preview` 按 tag 限制尺寸（`crates/services/autumn/src/api.rs:472-579`：attachments 1280px，avatars/icons 128px，banners 480px 等）；`serve_bytes` 流式/范围与统一 `Content-Disposition`（`:423-469`） | 预览对象非持久化元数据，按 tag 即时生成；避免先存储所有尺寸。我们可借鉴“按用途限制尺寸、按需生成、只存储少量变体”；但若想避免每次 CPU 重算，可以生成一次并缓存；需在 P99/资源之间权衡。 |
| OpenIM | `AccessURL` 支持 `image` 的 `format/width/height` 查询（`internal/rpc/third/s3.go:163-186`），底层 controller 可生成图片变体并缓存 | “原图 + 按参数生成变体 URL”模式，简化元数据表但不便做授权/缓存失效；Syncwave 的缩略图变体应固定尺寸/数量，不开放任意参数。 |

**适配建议**：本轮只做**服务端生成的固定尺寸图片缩略图**（例如列表/聊天卡片使用的单一边界尺寸），由 Files 负责；是否同步生成需衡量上传 P99 与图片解码成本（建议：小图同步、超大或生成失败降级为原图/占位并后台重试；不能阻塞永久失败）。SVG/HTML 等不作为可直接内联预览的图片；只对经解码校验的栅格图片生成。缩略图作为 Files 派生对象/元数据，不写入 Collaboration，不把预览二进制塞进 DB。

### 7.2 图片、头像与群头像

| 项目 | 证据 | 观察 |
| --- | --- | --- |
| Rocket.Chat | 房间头像单独使用 `Avatars` FileUpload store（`apps/meteor/server/lib/rooms/setRoomAvatar.ts:13-58`：删除旧 avatar 文件、插入新 avatar、设置 room `avatarETag`/上传来源、系统消息和广播）；用户头像类似（`apps/meteor/server/lib/users/setUserAvatar.ts:188-215`）；头像路由 `apps/meteor/server/routes/avatar/*` | 头像不是消息附件存储，而是 purpose 专用的独立 store；更换时删除旧文件。群/房间头像文件只被房间资料引用，服务端保存头像元数据和 ETag。可借鉴 purpose 隔离和“更换时释放旧文件”；但不应把头像元数据复制进消息/成员等其他表。 |
| Stoat | `FileUsedForType` 包含 `UserAvatar/ServerIcon/ChannelIcon/ServerBanner/RoleIcon/Emoji`（`crates/core/database/src/models/files/model.rs:61-84`）；`File::use_server_icon` 等（`crates/core/database/src/models/files/model.rs:169-223`）；头像/图标替换时标旧附件 deleted（`crates/delta/src/routes/servers/server_edit.rs:119-125`、`crates/delta/src/routes/channels/channel_edit.rs:123-125`、`crates/delta/src/routes/users/edit_user.rs:65-72`） | 头像/图标统一为普通附件实体，通过 `used_for` 绑定；旧附件标删后经 GC 删对象。统一 Files 生命周期，但 `used_for.id` 与对象 ID 混用且无强授权约束；我们保留统一实体 + 引用表，不保留其未校验 owner 的绑定。 |
| Synapse | 用户 profile `avatar_url`（`synapse/storage/schema/main/full_schemas/72/full.sql.postgres:567-571`）；房间头像 `m.room.avatar` 状态事件（`synapse/api/constants.py:106`）；媒体保留默认保护 profile/房间头像（`synapse/media/media_repository.py:1186-1217` `keep_profiles=True`） | 头像只存 MXC 引用；状态事件/资料归房间/用户业务；媒体仓库另存字节。**这正是“业务表只存文件 ID/引用”的头像模型**；但要补上访问授权（该版本媒体下载仍公开）。 |
| OpenIM | 用户/群 `FaceURL` 字段在 user/group 模型中作为字符串存储（grep 示例：`internal/rpc/group/group.go:139,635,885,1744`）；上传对象由 third 服务提供 | 只是 URL，没有文件实体/引用关系/权限；换头像/删群不联动文件。只能证明“URL 字符串容易失控”，不照搬。 |
| Mattermost | 用户资料图直接写 `users/{id}/profile.png` 到 filestore（`server/channels/app/users/profile_picture.go:33-51`），不经过 `fileinfo`；`fileinfo` 主要用于附件 | 头像与消息附件走两套存储，生命周期和权限也分开；这样做简单，但未来群/房间头像、Quota、保留策略会分裂。建议统一进 Files，用 purpose 区分。 |
| Zulip | 头像单独走 `upload_avatar_image`/`write_avatar_images`，并用 avatar hash/路径（`zerver/lib/upload/__init__.py:422-508`）；realm icon/logo 也有单独上传接口（同文件 `:558-...`） | 头像/组织图标是独立存储路径，不受 Attachment 的未认领清理影响；可借鉴 purpose 分离，但我们的统一 Files 可通过 purpose/引用表实现同样的保护，不需要独立服务。 |

**群头像接入建议（待授权/待 OpenSpec）**：
- 在 Collaboration 的 rooms 资料中增加文件引用字段（如 `avatar_file_id BIGINT`，与现有 `profile_version` 联动；当前 G2 设计未包含它，需更新 OpenSpec），不存放 MIME/尺寸/路径。
- 上传/更换群头像由群主/管理员发起：Files 上传 purpose=`room_avatar`，Collaboration 校验操作者权限后更新 `avatar_file_id` 与 `profile_version`，并发出资料变更事件；Files 根据事件维护 room_avatar 的 `file_references`，旧文件释放引用进入宽限清理。头像的下载授权走群/房间可见性（当前成员、群未解散等）；被移除成员/已解散群不能通过文件 ID 绕过。
- 用户头像不在本任务明确范围；如果后续做，仍需 Identity 与 Files 的 owner/引用协议，不能把用户头像塞进群头像 purpose。默认群头像可以是客户端确定性图案（不落库）或系统生成资源，但不应该是匿名可下载的共享文件。

### 7.3 客户端行为证据（抓取，不含 Electron 架构结论）

| 项目 | 客户端代码证据 | 行为/可借鉴点 |
| --- | --- | --- |
| Rocket.Chat | `apps/meteor/client/lib/chats/uploads.ts:257`（`UploadsStore` 维护上传中/失败/恢复状态）、`:409-412`（`cancel`）、`:520-590`（`xhr` 上传、进度 `xhr.upload.onprogress` 只显示到 99%、400/403 错误回显、取消 `xhr.abort()`、成功写入 result 并 persist 待发送记录） | 上传进度/取消/错误是本地交互态（待发），文件仍以服务端上传记录为正式实体；取消后本地移除并使请求中止。我们的渲染层可把待发/进度/取消放在 Zustand，正式文件元数据放 TanStack Query；不能把上传进度或本地 blob URL 当权威文件状态。 |
| Mattermost | `webapp/channels/src/actions/file_actions.ts:34-...`（`uploadFile` 通过 XHR 带 `client_ids`，`xhr.upload.onprogress` 回传 `FilePreviewInfo`，失败/插件拒绝走错误回调；客户端先传入 `clientIds` 再根据响应组装 `FileInfo`） | 上传与消息发送分离、失败有明确本地状态、服务端返回的 `FileInfo` 才进入正式状态。适合对照：我们的文件消息应先拿到 Files 返回的 file_id，再作为消息内容发送；失败不应生成假消息/假文件。 |
| Zulip | `web/src/upload.ts:475-510`（Uppy + `@uppy/tus`，endpoint `/api/v1/tus/`，支持断点指纹恢复）、`:68-69`（`compose_upload_cancel` 调用 `cancelAll`）、`:77-79`（上传中占位文本）；`web/src/upload_widget.ts` | 上传可取消/可续传的体验依赖 tus 客户端和 tusd 端钩子；用户体验上在正式消息中只插入上传成功后的 URL。若我们不引入 tus，本轮可以没有“断点续传”UI，但要显示真实上传中/失败/取消状态，不把本地预览误当成已发送。 |

本调研没有 Electron 客户端候选代码，故本表只提供普通 Web 客户端证据；Electron Main/Preload 的受控 IPC、token 边界和 CSP/sandbox 需要 UI 调研与设计合同单独验证，见 9.1、10.1，不能以这些 Web 客户端行为代替 Electron 验证。

## 8. 内容安全边界

| 控制点 | 代码证据 | 结论 |
| --- | --- | --- |
| 大小上限与其他配额 | Mattermost：Content-Length 与写入字节双重检查（`server/channels/app/file.go:811-839`），图片分辨率限制（`:1090-1094`）；Rocket.Chat：`FileUpload_MaxFileSize`（`apps/meteor/server/api/v1/rooms.ts:1441-1444`）及 `IUpload.size`；Zulip：realm 上传大小 + quota（`zerver/views/upload.py:465-487`）；Synapse：`max_upload_size` + `max_image_pixels` + `max_pending_media_uploads`（`synapse/config/repository.py:128-149`）；Stoat：每用途大小限制与 `max_pixel_side/max_mega_pixels`（`crates/services/autumn/src/api.rs:159-224`，`crates/core/config/src/settings.rs:375-380`） | 采用：按 purpose 的字节上限（流式计数，不只信 Content-Length）、图片像素/边上限、单条消息文件数上限、上传者配额（后续可加）。不要像 Stoat 一样把整个文件读入内存来校验（`crates/services/autumn/src/api.rs:195-207`），大文件/并发会内存爆炸；流式上传 + 临时文件/边写边算哈希。 |
| 类型检测/嗅探 | Stoat：`infer` 魔数 + MP4 细分 + 图片按实际内容验证（`crates/services/autumn/src/mime_type.rs:3-50`）；Tinode：`http.DetectContentType` 优先，失败时仅接受白名单前缀的客户端 MIME（`server/hdl_files.go:32-35,293-305`）；Synapse：仅信任上传请求头的 Content-Type（`synapse/rest/media/upload_resource.py:79-92`）；Mattermost：按扩展名猜 MIME + 图片解码（`server/channels/app/file_info.go:18-59`）；Rocket.Chat：客户端 type + 黑白名单（`apps/meteor/server/lib/utils/restrictions.ts:4-11`）；OpenIM：客户端传入 ContentType（`internal/rpc/third/s3.go:60-75`） | **魔数嗅探完整且落到存储 MIME 的本地证据只有 Stoat、Tinode 两个（Dendrite 只在缩略图判定时用 DetectContentType，见 `mediaapi/routing/upload.go:327-337`），不足 3 个项目**。因此若把“服务端魔数嗅探”定为硬要求，门禁未满，需补证据/单独结论；但它是最小安全加固，建议采用：以字节嗅探为主、扩展名/客户端声明只作辅助；对图片先解码验证内容。不要把“依赖客户端声明的 Content-Type”当安全边界。 |
| 强制下载/内联策略与响应头 | Zulip：`INLINE_MIME_TYPES` 明确排除 `text/html`、`image/svg+xml`、`text/xml`、`application/xhtml+xml`（`zerver/lib/mime_types.py:38-59`），其他类型强制 attachment；Rocket.Chat：`Content-Security-Policy: default-src 'none'`（`apps/meteor/server/lib/media/file-upload/lib/requests.ts:58`）；Synapse：`Content-Security-Policy: sandbox; default-src 'none'; ...`（`synapse/rest/media/download_resource.py:60-72`）；Stoat：原文件 `Content-Disposition: attachment`，预览仅图片（`crates/services/autumn/src/api.rs:423-469,563-578`）；Tinode：对 html/xml/application/text 强制 attachment（`server/hdl_files.go:147-162`） | 采用：下载响应不得由客户端决定 Content-Type；只对可安全内联的图片/文本类型 inline，其余一律 attachment；统一 `X-Content-Type-Options: nosniff`，下载响应加 CSP sandbox/default-src none；不把下载放进 Electron 顶级导航，不新开任意窗口/URL；文件名做 RFC 兼容编码并去掉路径控制字符。 |
| 图片安全/元数据 | Stoat：`strip_metadata`（EXIF 等）与图片解码限制（`crates/services/autumn/src/api.rs:288-294`，`crates/services/autumn/src/exif.rs`）；Synapse：`max_image_pixels`；Mattermost：图片解码与分辨率/动画帧处理；Rocket.Chat：sharp 解码图片、SVG 预览转 PNG（`apps/meteor/server/lib/media/file-upload/lib/FileUpload.ts:316-323`） | 采用：解码前限制像素与边，拒绝解码炸弹；缩略图/重编码路径考虑剥离 EXIF/GPS；SVG/HTML 不作为内联图片；GIF/动画需限制帧数/输出；不允许客户端控制转码参数。 |
| 对象存储边界 | OpenIM `publicRead:false`（`config/minio.yml:7`）；Mattermost 公开链接是显式开关且经签名 hash（`server/channels/api4/file.go:970-1020`、`server/channels/app/file.go:600-609`）；Zulip 用 nginx internal redirect 隐藏签名 URL（`zerver/views/upload.py:113-138`）；Rocket.Chat S3 ACL 可配置（`apps/meteor/server/lib/media/file-upload/config/AmazonS3.ts:89-92`） | 采用：MinIO bucket 私有，Files 独占凭据，网络只允许 Files 服务访问；对象 key 由 Files 生成且不包含客户端文件名；不把 S3 presigned URL 作为普通聊天下载入口。公开素材（贴纸等）如果未来要公开，应通过 Files 的公共只读路由做缓存/审核，而不是直接公开 bucket 或把对象 key 当能力。 |
| 病毒/主动内容 | Stoat 可选 ClamAV（`crates/services/autumn/src/clamav.rs:9-41`）；Rocket.Chat 有内容类型黑白名单；其他项目多数未扫描 | 本轮明确不做病毒扫描（计划 2.3 的“不扩展”），但必须限制危险类型的 inline 渲染/自动打开并记录为范围缺口；下载危险文件必须用户确认，不由 Electron 自动打开。 |

## 9. 对 Syncwave 的推荐最小方案（候选设计，待 lead 冻结）

### 9.1 服务边界与职责

- **Files 独立服务**：独立数据库、migrator/runtime 角色、迁移；拥有 `files`、`file_references`（及必要时未来 `upload_sessions`）、缩略图元数据/对象、MinIO bucket/凭据。现有 `syncwave-rust/services/files/README.md:1-8` 和 workspace（`syncwave-rust/Cargo.toml:1-3`）仍是边界占位，本调研不支持在这个 Phase 0 直接加包/表/依赖。
- **Collaboration**：继续拥有 `messages` 的 `content_type/content` 以及 rooms/member/recall/history visibility；只在消息/房间资料里存 file ID；不写 Files 表、不复制文件元数据；向 Files 发送可信业务事件/受权校验请求。
- **Identity**：提供/验证用户会话与内部调用者身份；Files 不存用户资料。**Realtime/BFF**：只做认证透传/路由，不复制文件业务授权规则；Renderer 不拿 token，Main 只通过受控 IPC 调 BFF/Files 路由，不允许任意 URL IPC。
- **为什么必须是 Files**：文件对象生命周期、上传授权、存储凭据、清理跨聊天/资料/贴纸等多个业务域，而且消息事务不能包含外部对象存储 I/O。把它放到 Collaboration 会导致聊天 DB 承担文件所有权和清理 I/O；放到 Identity 更不匹配。Stoat 把 Autumn 独立成服务、Rocket.Chat 用独立 `Avatars`/`Uploads` store、Zulip 用独立 `Attachment` 表都支持“文件是独立事实域”。
- 与 AGENTS 的 `File/UploadSession/FileReference` 归属一致；本调研建议表中仅 `files`+`file_references` 最小集合，`upload_sessions` 在只做单请求代理上传时暂不建（用 `files` 的 `uploading` 状态兼作上传意图）。若后续做预签名/分片，再引入 `upload_sessions`，作为同服务内迁移。

### 9.2 最小表候选（无 FK、BIGINT Snowflake、暂不下发实现）

```sql
-- 候选，Phase 0 冻结前不得落迁移
files (
    id            bigint PRIMARY KEY,
    owner_id      bigint NOT NULL,          -- 上传者，Identity 用户；无 FK
    purpose       text   NOT NULL,          -- message / room_avatar / (未来 sticker 等)
    state         text   NOT NULL,          -- uploading / ready
    name          text   NOT NULL,          -- 净化后的展示文件名，不含路径/控制字符
    content_type  text   NOT NULL,          -- 服务端嗅探/验证后的类型
    size          bigint NOT NULL,
    width         integer,                  -- 图片尺寸，非图片 NULL
    height        integer,
    has_thumbnail boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    CHECK (size >= 0),
    CHECK (purpose IN (...)),
    CHECK (state IN ('uploading','ready'))
);

file_references (
    file_id   bigint NOT NULL,               -- 无 FK，Files 本地校验存在性
    ref_type  text   NOT NULL,               -- message / room_avatar / ...
    ref_id    bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (file_id, ref_type, ref_id)
);
```

- 不存 `post_id/channel_id/team_id`、不存对象 key/URL（key 可由不可变 `id`+purpose 派生；若设计阶段认为跨 bucket/版本需要，再增 `storage_key` 并附 EXPLAIN/迁移依据）、不存 `sha256`（本轮不去重；若用于校验可在应用流中计算而不做唯一键）。不存 `Message/files` 的展示副本。
- 必需索引（待真实查询/EXPLAIN 证实，不凭直觉）：
  - `file_references(ref_type, ref_id)`：消息删除/撤回事件按 ref 批量删除、头像替换释放旧文件；
  - `files(updated_at) WHERE state='ready'`（或包含 uploading 的等效部分索引）：GC 顺序扫描候选；
  - 不预先为“按 owner 列表/文件名搜索”建索引（本轮无此需求，避免无证据索引）。
- 上传状态/GC 查询必须 keyset/限量分批，不用 OFFSET；引用删除与文件状态更新在 Files 本地事务内（但对象删除在事务外、可重试）；不跨库 JOIN。
- 如果 lead 最终认为未来贴纸/转发/多引用不确定，可用更小的 `files` 内嵌 `binding_type/binding_id` 单引用替代 `file_references`；但这会在群头像、贴纸引用、转发时改模型，且本轮范围已经含贴纸公共素材，因此本调研**首选独立 `file_references`**。这是替代方案比较的核心：多一张小表换更清晰的多业务 owner 引用与幂等事件处理。

### 9.3 API/事件/授权流候选

**上传（服务端代理）**
1. 客户端经 BFF 发起 `POST /v1/files`（认证、multipart/流式，purpose、原始文件名、可选业务上下文）。Renderer 不直接拿 token；由 Main 或受控 BFF 网络层带会话认证（沿用现有 S2 内部 caller/票据模式）。
2. Files 校验会话/调用者身份（Identity）；若 purpose 需要业务上下文（如 `room_avatar` 要群管理员），先在**事务外**调用 Collaboration 对应内部授权接口（发送/管理员权限）。此调用失败则拒绝，不写文件行。
3. Files 在 Files DB 插入 `state='uploading'` 行并生成 Snowflake ID；流式写入 MinIO 对象（限额、计数）；嗅探类型/验证图片/生成缩略图；成功则条件更新 `state='ready'`，返回 `file_id` 与最小展示元数据（name/content_type/size/width/height/has_thumbnail；不含对象 key/URL）。失败删除对象/保留 uploading 状态待 TTL 清理，并返回明确错误。
4. 用户若不发送，宽限期后 GC；若不希望“上传到最后一把流”阻塞 DB，可未来改两阶段 upload session，但本轮不必。
5. 发送消息时：Collaboration 收到 content 只含 file ID；在消息事务**之前**调用 Files 内部 `validate-for-message`（`file_ids`, sender, purpose=message, ready；同时把校验租约更新到 `updated_at` 或等价字段以保证防 GC 宽限），验证所有 ID 都属于发送者且可用；失败则不允许用这些 ID（防止伪造/引用他人文件/过期 ID）。校验成功后 Collaboration 在自己的本地事务中写消息/`room_seq`/事件/Outbox（事务内无 Files 调用）。
6. 提交后 Collaboration 通过既有 Outbox 发出消息事件（创建/撤回/删除/更新）。Files 消费者幂等维护 `file_references`（只提取文件 ID；具体事件契约—新事件还是复用既有事件并携带 file_ids—需在 Lead 冻结中确定）。文件引用仅做生命周期保护，不是下载授权。发送重试由既有 `client_msg_id` 幂等保证，不重复创建消息/引用。

**下载/元数据/缩略图**
1. 对外只给受控入口（BFF/网关 → Files 或 Files 内部 API）。下载请求带业务上下文（`message_id`/`room_id` 等）与用户身份；**不在 URL 放 token/预签名 URL**，对象 key 不下发。
2. Files 先读自己的文件行（存在/ready/非删除），对每个允许的引用上下文调用对应业务 owner 的**当次**授权内部 API：
   - 消息附件：Collaboration 校验用户是否有权读取 `message_id`（当前成员/历史下界/加入前边界/撤回/删除/群解散等全部由 Collaboration 规则决定），并确认消息 content 中包含该 file ID（或 Files 引用可信上下文）；不能只查“现在是成员”。
   - 群头像：Collaboration 校验 room 未解散、用户可见该房间资料、该 file ID 是当前/允许版本头像；旧头像应被拒绝。
   - 贴纸/公共素材（未来）：由贴纸 owner 服务判公共/收藏可见性，Files 不自行决定。
   - 未绑定上传：仅上传者可读自己的 uploading/ready 文件做预览；绑定后不再有“上传者万能豁免”（除非产品明确要求，见未决问题；不能照搬 Mattermost owner 特例）。
3. 全部通过后由 Files 服务端流式读取 MinIO（Range/HEAD、条件请求）返回；不 302 到对象存储签名 URL，不暴露 bucket。缩略图/原文件都走同一授权路径；响应设安全头（见 8 节）。元数据 JSON 接口和字节接口分开计量 P99。
4. 授权失败/撤回/被移除/解散：授权请求返回 403/404（按产品安全语义统一，避免泄露存在性），旧响应/客户端缓存不得作为授权依据；不在 Files 做长期权限缓存；如需要缓存，必须以 Collaboration 的版本/epoch 失效且 fail-closed。**流式传输开始后的撤权**无法自动中断已开始的大文件；建议用文件大小/下载时限与“每次新请求重鉴权”约束，并在设计里明确这一语义（见未决问题）。

**数据读取路径（避免复制元数据）建议**
- 消息持久化只存 `file_id`；展示文件元数据时，推荐由对应读取入口（BFF/或 Files 的批量元数据接口）按用户和上下文受权解析，结果作为**读取时视图**返回，不写回消息表。若客户端直接向 Files 批量取元数据，必须携带可验证上下文且逐文件/批量授权由业务 owner 判定；不可开放无上下文、只凭 file ID 的公开读取。
- 这与 Mattermost 的“post 只有 file_ids + 客户端另查 file info”形态接近，但增加了服务端所有权鉴权（Mattermost 在其 `/files/{id}/info` 等 API 中按频道校验），符合我们“Messages 只存 ID、元数据由 Files 拥有”的方向。具体由 Collaboration 读取 API 内联视图，还是客户端二次调用 Files，需要冻结（影响 WS/离线缓存/延迟；见 11 节未决问题）。

### 9.4 替代方案比较

| 方案 | 内容 | 优点 | 成本/否决点 | 结论 |
| --- | --- | --- | --- | --- |
| A（推荐） | Files 独立服务；消息仅存 file ID；Files 持 `files`+`file_references`；下载每次回调业务 owner 鉴权；代理上传/下载；无去重 | 边界清晰；撤回/移除/群解散即时失效；无元数据副本；最小无跨库耦合 | 每下载一次跨服务授权调用；事件消费者；实现/测试量中等 | **推荐** |
| B | 文件放 Collaboration 同库同服务（Mattermost/Zulip 式） | 事务一致、绑定/删除简单，少一个服务 | 违反计划 Files 归属；文件清理/对象存储 I/O 进入聊天服务；头像/贴纸耦合 | 拒绝 |
| C | Files 只存文件，消息引用只由 Collaboration 持有，Files 清理时查询 Collab | 表更少，无事件/引用表 | 清理需要反向查询、无保护索引；跨服务调用在 GC 热路径；业务表里需建文件→消息反向索引，且“Files 拥有 FileReference”落空 | 备选，仅在 lead 否决 ref 表时考虑 |
| D | Files 存 `files.binding_type/binding_id` 单引用，替代 refs 表 | 少一张表，适合“一文件只用于一个消息/头像” | 贴纸/头像/转发/多引用需迁移；事件幂等替换不如唯一复合键自然 | 备选（本轮范围较窄时） |
| E | 客户端预签名直传 + Files 只做元数据 | 上传不经过应用带宽，扩展性好 | 需要上传会话、防滥用、对象写权限、取消/完成补偿、预签名 URL 的生命周期和撤权；3 项目代码证据不足 | 本轮不做，未来单独立项 |
| F | 文件元数据复制进消息（Rocket.Chat/Stoat 式） | 读取快/实现简单 | 违反 owner/最小字段，产生漂移；撤回/删除清理复杂 | 拒绝 |
| G | 下载只凭 media ID/不可猜 ID（Synapse/Stoat/Tinode 式） | 实现最简单、支持 CDN | Snowflake ID 可猜；撤权/撤回/移除无法即时生效；不符合安全约束 | 拒绝 |

### 9.5 Rust 对象存储实现选择评估（只评估，不加依赖）

| 候选 | 本地代码证据 | 能力/适配 | 成本/风险 | 备注 |
| --- | --- | --- | --- | --- |
| `aws-sdk-s3` + `aws-config` | Stoat：`crates/core/files/Cargo.toml:27-28`、根 `Cargo.toml:110-111`（`aws-config 1.5.5`、`aws-sdk-s3 1.46.0`）；`crates/core/files/src/implementation/s3_impl.rs:17-45` 使用自定义端点 + `force_path_style`，`47-119` put/get/delete，带 AES-GCM 加密 | 成熟官方 SDK；支持 MinIO/S3 兼容、流式读写、multipart、presign、条件请求；与现有 Tokio 异步匹配 | 依赖树较重、编译时间；需正确配置 endpoint/region/path-style；需自己实现桶初始化/错误映射 | **本轮首选候选**，有本地真实生产使用证据 |
| `object_store` | 本地候选仓库**未找到**使用它的代码（证据缺口）；官方文档显示 AWS 后端支持 S3 兼容 endpoint、multipart、以及 `Signer`（SigV4 签名 URL）（<https://docs.rs/object_store/latest/src/object_store/aws/mod.rs.html>） | 面向对象存储的 Rust 抽象，API 简洁、异步；可替换后端；但当前项目不需要多后端抽象 | 无本地使用/运维案例；presign/multipart 等选项与 AWS SDK 不完全等价，错误/重试细节需验证 | 备选；若选它需先做真实 MinIO 试验并补证据 |
| 自研 S3 HTTP 客户端/直接 reqwest | 无本地证据 | 看似轻 | 签名、分片、重试、兼容性风险最高 | 拒绝；用成熟库 |

- 评估建议：Files **仅在适配层**依赖对象存储库；业务层调用“put/get/delete/head/stream”最小接口（不提前建多实现框架）。真实测试必须依赖真实 MinIO（见 10 节）；不因选库引入对象存储公开访问。若采用 `aws-sdk-s3`，注意 `force_path_style` 对 MinIO、区域/endpoint 配置，应用启动时初始化 bucket（或由部署初始化，Files 只验证）；依赖版本随 workspace 锁定，不在本调研中添加。

## 10. 测试、EXPLAIN 与性能建议

### 10.0 现有测试证据（抓取，供设计测试参照）

| 项目 | 测试代码证据 | 观察/缺口 |
| --- | --- | --- |
| Mattermost | `server/channels/api4/file_test.go:275`（TestUploadFiles）、`:1413`（TestUploadFileMultipartBodyTooLarge）、`:2492`（TestGetPublicFile）、`:2914`（TestUploadFileABACEnforcement）；`server/channels/app/file_test.go:503`（TestGenerateThumbnailImage）、`:772`（TestPermanentDeleteFilesByPost）、`:884`（TestFilterFilesByChannelPermissions） | 有上传大小、公开链接、ABAC、缩略图与永久删除测试；缺少“跨服务文件授权”等我们需要的边界（它本来就是单体）。 |
| Rocket.Chat | `apps/meteor/server/lib/media/file-upload/lib/FileUpload.test.ts:178-348`（文件 URL/JWT/room token 授权用例）；`apps/meteor/tests/e2e/file-upload.spec.ts:236`（not-member 场景）；`apps/meteor/tests/end-to-end/api/http-routes.ts:434,858,982`（未知文件/鉴权失败 HTTP 路由） | 授权与 HTTP 入口测试较完整；可借鉴“未授权/不存在统一行为”和 E2E 会员边界；其中 `FileUpload.test.ts` 是 mock 模块单测，不直接说明对象存储真实链路，真实 MinIO 链路仍需我们另测。 |
| Zulip | `zerver/tests/test_delete_unclaimed_attachments.py:66-...`（未使用缩略图/未使用上传/已用上传/归档消息/计划消息等清理分支）；`zerver/tests/test_upload.py`、`zerver/tests/test_attachments.py` 存在；tusd 钩子测试 `zerver/tests/test_tusd.py:139-310`（未登录拒绝、大小/配额、deferred size 等） | 清理矩阵覆盖细：未用上传、已用上传、归档、计划消息、批处理；tusd 测试可借鉴上传钩子的认证/大小/配额边界。适合照此设计 Syncwave 的“何时可删/何时必须保留”测试矩阵。 |
| Synapse | `tests/media/test_media_retention.py:203,238`（local/remote retention）；`tests/media/test_media_storage.py` | 测保留/媒体存储，不测消息成员授权（该版本没有该特性）。 |
| Stoat | `crates/core/files/tests/integration_test.rs:1-40`、`crates/core/files/tests/s3_test.rs:1-40`：直接 `S3Storage::from_config(...)`，真实 create_bucket/encrypt/upload/fetch/delete（需要外部 S3/MinIO 与配置） | **真实对象存储集成测试的写法**可借鉴：不 mock S3 客户端，测试环境提供真实 endpoint/凭据；注意其测试依赖全局配置和真实外部服务，需在验收脚本中管理。 |
| Tinode | `server/db/postgres/tests/postgres_test.go:250`（FileStartUpload）、`:1014`（FileFinishUpload）、`:1289`（FileDeleteUnused）；其他 DB adapter 也有同类测试 | 上传状态机/无引用删除测试好借鉴；它未覆盖服务端授权链接 owner。 |
| OpenIM | 本轮搜索未找到针对文件上传/预签名/对象清理的独立测试代码（`internal/rpc/third` 下未见 *_test.go 候选中的上传测试） | **证据缺口**，不据其接口冻结实现。 |

与本任务对应的最小新增测试矩阵应覆盖上表没有覆盖的跨服务点：发送校验、撤回/移除/解散/换头像后的授权、消息历史地板、无上下文直取文件、真实 MinIO 字节流与故障。具体见 10.1–10.3。

### 10.1 真实 MinIO/真实字节流测试（禁止 mock）

- 使用项目已授权的真实 MinIO（当前 `syncwave-rust/deploy` 中尚未见 MinIO 配置，需在 Wave 3 的 Sandbox/环境准备中补充真实服务；本轮未启动/停止任何容器）。测试必须走真实 HTTP/S3 API 与真实 PostgreSQL/Redis（若 Files 用不用 Redis 需先证明必要；本轮不建议把 Redis 当文件事实源）。
- 上传/下载链路：真实字节内容（至少 1KiB、1MiB、10MiB 的确定性随机/固定内容）从 HTTP 客户端到 Files 到 MinIO 再回读，校验 SHA-256/字节一致；覆盖 0 字节（如果允许）和边界大小为 0/上限/上限+1；不能只测小文件。
- 对象存储故障：配置错误 endpoint/credentials 作为真实失败；受控网络代理/停止 MinIO 仅在验收边界用于故障注入（不 mock S3 客户端），验证 DB 上传态/重试/清理/错误码；测试后恢复并留证据。
- 必须断言：下载响应不带对象 key；未授权不返回对象字节；跨服务授权失败不触发任何 MinIO 读；撤回/移除/群解散/替换头像后新请求被拒绝；上传写对象失败不会留下 `ready` 行；DB 事务失败不会错误删除已提交消息；GC 仅删除无引用且超过宽限的对象。
- 文件权限用例：上传者自己预上传预览（允许）→ 发送后消息成员（允许）→ 移出成员（拒绝）→ 重新邀请且历史地板生效（加入前不可见）→ 撤回消息（拒绝）→ 群解散（拒绝）→ 群头像替换后旧头像（拒绝）→ 无上下文/伪造 message_id（拒绝）→ 消息里有 file_id 但 file 不属于发送者（发送校验拒绝）→ 重试同一 client_msg_id（幂等，不新增绑定）→ 同一 file 第二次绑定另一个消息（按冻结规则拒绝）→ 文件与消息不同 room 的上下文（拒绝）。
- 类型安全用例：伪造扩展名/Content-Type（例如 HTML 伪装 png）被嗅探/拒绝或强制 attachment；图片解压炸弹/超大像素被拒绝；SVG/HTML 不内联；文件名含路径分隔符/控制字符/NUL/超长 Unicode；响应头 `Content-Disposition: attachment`、CSP/nosniff 断言。
- 清理/补偿用例：未绑定上传 TTL、引用释放后 TTL、删除/撤回事件重放、事件乱序/重复（唯一键幂等）、上传响应丢失重试（产生新 file ID 与旧孤儿清理）、GC 与发送校验并发（校验租约不误删）、对象删除失败重试/对账、storage 中多余对象删除仅限 Files 前缀。
- 客户端/Electron：Main 持 token、renderer 不拿 token 的边界下，图片/文件必须经受控 IPC/受权路由加载（禁止任意 URL IPC）；验证 CSP、沙箱、无自动打开、不把任意外部 URL 交给 Main；保存/下载对话框安全；真实打包/窗口行为按项目验收。
- 导入/兼容：现有文本消息/撤回/同步不回归；`request_hash` 在新增文件消息类型后对旧文本消息保持兼容（旧文本消息的 content_type/content 不变）。本轮不实现，需在未来 change 的迁移/契约中验证。

### 10.2 查询/索引/EXPLAIN 关注点

- Files 运行时 SQL 候选清单（实现时建立清单并逐条 EXPLAIN）：
  1. 创建 uploading 文件行：`INSERT`（PK/唯一约束）。
  2. 完成上传：`UPDATE files SET state='ready', size=..., width=..., height=..., has_thumbnail=..., updated_at=now() WHERE id=$1 AND state='uploading'`（主键点更新）。
  3. 读取文件：`SELECT ... FROM files WHERE id=$1`（主键）。
  4. 引用写入：`INSERT INTO file_references ... ON CONFLICT DO NOTHING`（复合主键）。
  5. 引用释放：`DELETE FROM file_references WHERE ref_type=$1 AND ref_id=$2`（需 `(ref_type, ref_id)` 索引）。
  6. 单文件引用查询/授权定位：`SELECT ref_type, ref_id FROM file_references WHERE file_id=$1`（主键前导列）。
  7. GC 候选：`SELECT id FROM files WHERE state='ready' AND updated_at < $1 AND NOT EXISTS (SELECT 1 FROM file_references r WHERE r.file_id = files.id) ORDER BY updated_at LIMIT $2`（部分索引 + 反连接；待 EXPLAIN，避免大表全扫/大排序）。
  8. 上传超时清理：`... WHERE state='uploading' AND updated_at < $1 ORDER BY updated_at LIMIT ...`（部分索引）。
  9. 对账：按 `updated_at`/file ID 游标分批读取，不用 OFFSET；存储对象列表分页。
- 目标：点查/唯一键/索引范围读取 P99 ≤ 5ms；列表/同步多表查询 ≤ 10ms（各服务计划 6.2）；在代表性数据（至少 10 万 `files`、足够 `file_references`，并与 100 万消息/30 万成员等联合场景）下做 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，不能用小样本估算。GC 的 `NOT EXISTS` 在候选行很多时可能退化为大扫描/哈希反连接；需用部分索引 + LIMIT/keyset，保留计划和缓冲证据；若仍超预算，先改查询/索引/清理批量而非放宽门槛。
- 不建“无证据索引”：`files.owner_id`、`files.purpose`、`file_references(ref_id)` 单列等仅在被真实查询使用后添加。JSON 内容不建 GIN（文件 ID 列表无需被检索；授权由业务 owner 的 message ID 完成）。若最终选择在 Collaboration 消息 JSON 里放 file IDs，**不要为了反查文件→消息建立 JSON GIN**；用 Files 引用表或 Files 内部 API，避免无依据的索引。
- 跨服务授权调用不在 PostgreSQL 事务内；需要记录/观测其耗时与失败率。SQL 点查在微秒-毫秒级，整体 JSON P99 仍受一次内部 RPC 影响；设置超时必须 fail-closed（拒绝访问），不能超时后放行或回退到缓存授权。

### 10.3 接口性能与传输性能分开

- JSON 接口（上传意图/元数据、授权判定、完成/删除状态、批量元数据等）按计划 6.3：P99 <100ms，热点 ≤50ms；1/5/10 并发档、每档每接口至少 1000 个有效样本、预热后统计，保留原始样本。
- 字节传输单独测量：上传/下载 1KiB/1MiB/10MiB 有效样本的首字节、总耗时、吞吐、取消/重连/失败率；不得把大文件传输时间混入 JSON P99，也不得以“文件大”为 JSON 不符合预算的借口（元数据授权接口必须单独达标）。记录硬件、网络、MinIO 配置，场景预热与缓存状态；上传/下载不能以“读入内存”规避流式要求。
- 观察/资源：Files 的内存峰值（上传缓冲、图片解码）、CPU（缩略图/解码）、MinIO 对象数/存储、PG 连接/锁（文件行更新、引用插入、GC 删除）；下载授权故障/超时计数；GC 落后/对象对账差异。GC 大范围删除要限制批量与速率，避免影响正常写入。

## 11. 未决问题（交 lead 在 Phase 1/设计冻结前决定）

1. **绑定/事件契约**：Files 的 `file_references` 是由现有 `message.created`/`message.updated` Outbox 事件（含 file ids）幂等维护，还是新增专用的最小 file-ref 事件？是否需要 Files Inbox/失败记录，还是幂等消费者 + GC 对账足够？必须在“不复制正文/事件数据最小化”和“跨服务可靠性”间选一个。
2. **下载授权上下文与调用方向**：由 Files 拿文件 ID + 客户端提供的 message/room 上下文回调 Collaboration 校验，还是由 Collaboration/BFF 先校验再传受权内部令牌给 Files？是否要求每个下载都带上下文（推荐的准确模型），还是允许“仅文件 ID + Files 引用表查上下文”？后者的 pre-join/撤回语义与事件延迟竞态风险更大。谁负责把消息历史中的 file ID 换成显示元数据（客户端二次请求 Files，还是读取 API 内联受权视图）？
3. **上传接口形态**：单请求服务端代理上传是否足够；还是需要两阶段上传意图/上传会话表（便于进度、取消、重试、预签名扩展）？单请求失败后客户端重传会生成新 file ID，如何与现有 `client_msg_id` 幂等/去重 UI 衔接？每个 purpose 的大小/数量/配额上限。
4. **单文件使用次数**：本轮是否严格“一文件只能绑定一个消息/头像”？是否允许发送重试或同一消息二次编辑复用同一文件 ID？后续转发/复制图片是复制文件记录还是允许对象多引用？这决定 `file_references` 主键和 GC。
5. **可见性策略**：已绑定文件在以下情形是否可下载：发送者被移出群后仍能用自己的文件？（Mattermost/Zulip 允许上传者读取；Rocket.Chat 依赖房间成员；需冻结）撤回消息后发送者/接收者是否都可下载？群解散后的历史文件是否永久不可读？成员重新加入（旧 membership_epoch/join_seq）是否可读历史文件？**必须与 Collaboration 现有历史下界/权限规则一致，不能只按当前成员。**
6. **保留/删除/宽限**：未绑定上传、引用释放后、头像替换后分别保留多久？用户能否删除自己未发送的上传？已发送消息/文件的用户删除请求如何处理（消息撤回/删除与文件硬删的先后）？群解散后何时清理对象？是否需要 tombstone/审计？宽限与 GC 频率需要数值预算。
7. **缩略图**：同步还是异步生成？尺寸/数量/格式（WebP/JPEG/动画 GIF）？是否剥离 EXIF/位置？失败降级原图还是占位？解码/像素上限是多少？是否允许 SVG/HTML 作为文件但不内联？这些直接影响上传 P99、CPU 与安全。
8. **群头像**：G2 明确不做群头像上传，需要 lead 决定是否在 Wave 3/单独 change 增加。若增加：rooms 的 `avatar_file_id` 字段、权限（仅 owner/admin 或全部成员）、`profile_version` 是否递增、默认头像/系统生成方案、旧头像保留策略、成员移除/解散后权限、是否需要裁剪尺寸/格式。
9. **用户头像/贴纸/其他 purpose**：本轮 Files 是否只支持 `message` 与 `room_avatar`？贴纸公共素材进入 Wave 4 时，其 owner 服务、授权逻辑（登录可见/收藏/包可见）、文件 purpose 与引用类型不得在本轮写死；用户头像是否另案处理。
10. **内容类型/消息 contract**：新增文件消息用 `content_type='file'` 一种，还是 `image` 与 `file` 两种业务类型？图片识别是否完全由 Files 的 MIME 决定？是否保留“图片+文件”混合候选列表/Optional？文件名/展示信息是否在读取时由 Files 注入（非持久化）？是否允许一次消息最多 N 个文件，N 取多少？
11. **用户/撤回/删除存在性语义**：无权访问时统一 404 还是 403？引用已释放但对象还在宽限期时，客户端显示“不可用”还是继续缓存旧图？流式下载已开始后权限被撤销，是否要求中断？本地缓存/ETag 是否会绕过撤权（建议下载响应禁止共享缓存，按产品体验权衡）。
12. **对象存储与运行**：选择 `aws-sdk-s3` 还是 `object_store`；MinIO bucket/前缀/区域/凭证/网络隔离；是否启用服务端加密或应用层加密（Stoat 有应用层加密；我们倾向依赖 MinIO/磁盘访问控制，本轮加密属安全加固可选）；对象版本/生命周期规则是否用于未完成 multipart（本轮不做分片则可简单清理）；与现有部署/健康检查/验收证据的衔接。
13. **安全加固门禁**：魔数嗅探完整代码证据只有 2 个项目（Stoat、Tinode；Dendrite 为部分邻接证据），不足 3 项目；若要把它作为 Phase 0 必须冻结的规则，需由 lead 接受“作为安全最低标准直接采用”或补第三份代码证据；病毒扫描本轮不做，但需要明确危险类型下载/打开策略（Electron 保存对话框/禁止自动打开）。
14. **字节传输与 CDN/大文件**：本轮是否只保证本地/局域真实 MinIO 链路，不做 CDN、分片续传、断点下载恢复？大文件上限多少（10MiB 仅作为测量档，不代表产品上限）？是否需要 Range（建议支持，便于音视频未来与下载恢复）？

## 12. 附：关键文件快速索引

- 现有 Files 边界：`syncwave-rust/services/files/README.md:1-8`；workspace 成员未含 Files：`syncwave-rust/Cargo.toml:1-3`。
- 现有消息模型与内容校验：`syncwave-rust/services/collaboration/migrations/0001_collaboration_init.sql:61-92`（messages）、`:14-35`（rooms）、`:37-57`（room_members）、`:94-...`（room_events）；发送校验 `syncwave-rust/services/collaboration/src/service.rs:1249-1360`。
- G2 群头像排除：`openspec/changes/g2-contacts-groups/proposal.md:17`；G2 群资料/版本语义：`openspec/changes/g2-contacts-groups/design.md:128-166`。
- 计划中的 Files 归属与数据模型约束：`docs/refactor/complete-im-system-scope.md:50,80,93,106`；`docs/refactor/wechat-im-parity-plan.md:53-64,102-106,154-157`；最小表/无 FK/查询/性能：`docs/refactor/wechat-im-parity-plan.md:53-58,110-128`。
- 本调研未新增任何源码依赖；未修改 `openspec/`、`tasks.md`、`AGENTS.md` 或其他调研文件。

> 备注：本文件中的性能/测试建议尚未执行，不构成通过证据；真实 MinIO、真实字节流、真实 PG/Redis 与 Electron 的验证需在相应 Wave 的 Apply/验收中完成并留证。
