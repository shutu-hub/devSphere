# OpenIM 对象/文件能力契约（任务 10.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。对应 [tasks](../../openspec/changes/openim-im-parity/tasks.md) 10.1；配套 [对象验收计划](openim-object-files-acceptance-plan.md)、[Files 服务说明](../../syncwave-rust/services/files/README.md)、[既有 Files 验收计划](im-files-acceptance-plan.md)、[OpenSpec openim-object-files](../../openspec/changes/openim-im-parity/specs/openim-object-files/spec.md)。

状态：**任务 10.1 契约与验收计划冻结；10.2 upload session 0003 迁移已实现并通过真实 PostgreSQL 验证；10.3 multipart/form 对象上传、访问 URL 与重定向 API 已实现并通过真实 Identity/PostgreSQL/MinIO HTTP 验证；10.4 过期上传会话/孤儿对象清理与对象访问授权、URL 有效期、真实 Identity 会话撤销拒绝，以及真实 Collaboration 消息/成员移除/撤回后的 grant 拒绝已实现并通过真实 Files/Identity/Collaboration/MinIO 验证；10.5 消息附件引用与主链读穿/确认/释放已实现并通过真实 Files/Redis/PostgreSQL/NATS/MinIO 与真实消息 worker 分阶段验证；10.6 Files 上传/授权/verify 全量回归与当前 Collaboration 房间头像/Sticker 来源/文件消息回归已完成并通过真实 Files/Collaboration/Identity/PostgreSQL/NATS/MinIO 验证；10.7 真实 MinIO 容器故障/重启、上传取消、过期清理与访问控制矩阵已完成并通过真实 Files/Identity/PostgreSQL/MinIO 验证**。本文件不是整体实现或验收通过声明；完整 OBJ-FAULT-01 的 PostgreSQL/worker 崩溃、超时/5xx、性能/并发/EXPLAIN 与最终独立验收仍未完成。消息用户删除/清除/物理删除/销毁的对应接口尚未实现，相关对象拒绝未在本轮伪造为已验证。现有 Files 单请求 `POST /v1/files`、metadata/content/thumbnail、grant、reserve、引用事件、GC 与 Client 能力保持有效；本契约只冻结新增对象 API、上传会话/完成/访问/清理边界，不新建第二套文件服务或对象事实源。

来源基线：`openimsdk/open-im-server` 提交 `a101d85ec16cc21bec60005169725adc1ae5649a`、`openimsdk/protocol` `v0.0.73-alpha.20` 的 [third.proto](https://github.com/openimsdk/protocol/blob/v0.0.73-alpha.20/third/third.proto) 与 [s3.go](https://github.com/openimsdk/open-im-server/blob/a101d85ec16cc21bec60005169725adc1ae5649a/internal/rpc/third/s3.go)。OpenIM 的 object/RPC 形状作为能力映射参考；Syncwave 的最终接口采用自己的可读字段、文件身份和权限模型，**不复制 OpenIM 的 URL/对象 name 作为客户端可控事实**。

## 1. 边界与不变量

- **唯一 owner**：Files 拥有 `files`、`file_references`、上传会话、对象字节的生命周期、缩略图和读取授权；对象字节只由真实 MinIO 保存，私有 bucket 不对客户端开放。消息、房间、Sticker、Moment 只保存 `file_id`/受控引用，不保存对象 key、bucket、凭据或第二份可写元数据。
- **不新建第二事实来源**：对象 API 与现有 `POST /v1/files` 都必须落到同一个 `files` 行、同一对象存储/同一 key 规则和同一引用/GC 生命周期。MinIO 是 upload ID、分片、ETag 和对象字节的权威；Files PostgreSQL 是文件身份、上传会话、内容类型/大小、引用/授权状态和 GC 状态的权威。不得在客户端/进程内存/第二张表维护可供读取的并行文件事实。
- **身份与授权**：外部请求使用 Identity access token，由 Files 通过真实 `POST /internal/v1/auth/sessions/verify` 校验当前 user/device/session/platform；文件读取沿用既有 `file-grants`（`X-Syncwave-File-Grant`）和当前 ready/引用/owner 规则。对象 API 不接受客户端提供的 owner、bucket、object key、S3 凭据、长期 URL 或 `urlPrefix`。
- **不可信输入**：客户端文件名只作展示（1..200 字符）；`content_type` 只是提示，最终类型由 Files 真实字节嗅探/图片解码决定。`hash`、对象 `name` 路径、`absolute`、`millisecond`、`cause` 等服务端/内部字段不作为最终 API 输入；不采用客户端 hash 去重、跨用户对象共享或任意对象路径写入。
- **上传/读取安全**：预签名上传 URL/form 只能写入该上传会话的服务器派生 key、固定分片/大小范围，且有效期短；访问 URL 只绑定 ready 文件、当前已授权调用者和短有效期。对象 URL 不得绕过 Files 权限成为永久地址；授权失效时已经签发的访问 URL 最多存活其短 TTL，新的 URL 请求必须重新授权。
- **生命周期**：上传会话、文件记录、引用和清理必须 durable；服务重启/进程崩溃/重复请求后仍可完成或安全失败，不允许只存在内存中的上传状态。取消、过期、完成失败、孤儿对象和消息引用释放继续由 Files 既有 GC/对账责任收敛，不能删除仍有有效引用的对象。
- **既有能力**：现有 `POST /v1/files`、`GET /v1/files/{file_id}`、`POST /v1/files/metadata`、`GET /v1/files/{file_id}/content`、`GET /v1/files/{file_id}/thumbnail`、内部 reserve、文件引用 Outbox/Worker、grant 和 GC 仍是最终能力；对象 API 必须与它们共享 purpose、max bytes、安全位图、缩略图、引用和权限规则，不能绕过或替换。
- **明确不做**：不在本任务实现 FCM/JPush/GeTui 推送令牌/角标（9.x）、消息内容类型/流式处理（8.x）、客户端 UI（11.x）、生产部署或独立验收；本任务只冻结 10.1 契约。

## 2. OpenIM object 能力到 Syncwave 的映射

| OpenIM third.proto RPC / 行为 | Syncwave 最终端点 | 说明 |
|---|---|---|
| `PartLimit` | `GET /v1/object/part-limit` | 按 purpose 返回分片/大小限制；不接受客户端凭据或 name |
| `PartSize` | `POST /v1/object/part-size` | 按 purpose + size 返回服务端计算的 part size/count |
| `InitiateMultipartUpload` | `POST /v1/object/multipart/initiate` | Files 生成 file/upload；不接受 hash/urlPrefix/绝对路径 |
| `AuthSign` | `POST /v1/object/multipart/sign` | 为会话和指定分片签发短时真实 MinIO 上传 URL |
| `CompleteMultipartUpload` | `POST /v1/object/multipart/complete` | 真实 MinIO 校验并完成，Files 行转 ready |
| `AccessURL` | `POST /v1/object/access-url` | 只给已授权 ready 文件签发短时 URL |
| `InitiateFormData` | `POST /v1/object/form/initiate` | 服务端生成受限 POST policy；不接受绝对 key/任意有效期 |
| `CompleteFormData` | `POST /v1/object/form/complete` | 校验真实对象后完成同一 Files 行 |
| `ObjectRedirect` | `GET /v1/object/redirect/{file_id}` | 授权后 302 到短时签名 URL；无长期地址/凭据 |
| `DeleteOutdatedData` | Files `files-worker` 有界 GC + 会话过期/孤儿对账 | 不新增公开删除/清理端点；运维运行同一 worker/对账路径 |
| `FcmUpdateToken`/`SetAppBadge` | 归 Notifications 9.x | 不在 Files/对象契约实现 |
| 上传/删除日志 RPC | 不在本任务范围 | 不新增日志存储/管理面 |

**与 OpenIM 的有意差异**：Syncwave 不把 `name` 作为 S3 key，也不按客户端 hash 去重、不返回长期对象 URL、不信任客户端 MIME/URL；所有对象 key 由 Files 从 file_id（及服务端用途目录）派生，客户端只能通过 file_id、upload_id、短时 upload/access URL 或 form fields 操作。该差异不降低功能覆盖，而是满足本项目文件所有权/授权/无第二事实源约束。

## 3. 身份、限制与分片计算

- `purpose` 必须是当前 Files 允许的 `message|moment|sticker|room_avatar`。目的不能被客户端改写到不支持的值；消息/动态上限沿用现有 **25 MiB**，sticker/room_avatar 上限沿用 **5 MiB**。form/multipart/现有单请求上传都使用同一 purpose 上限，未来如改上限必须先更新契约和真实测试。
- 分片限制以 Files 配置为准，但 10.1 冻结默认值：`min_part_size = 5 * 1024 * 1024`，`max_part_size = 25 * 1024 * 1024`；按 purpose 的 `max_file_bytes = purpose_max` 计算 `max_parts = ceil(max_file_bytes / min_part_size)`（message/moment 为 5，sticker/room_avatar 为 1）。`part_size = clamp(ceil(size / max_parts), min_part_size, max_part_size)`，`part_count = ceil(size / part_size)`；服务端返回实际值，客户端不能通过任意 `part_size/max_parts` 绕过限制。响应必须同时给出 `max_file_bytes`，所有大小以十进制字节计数。
- `name` 1..200 字符（沿用 Files 展示名限制）；`size` 1..purpose_max；`purpose` 必填；`content_type` 可选且不作为最终类型；`idempotency_key` 必填 OpaqueId（1..64 字节、既有字符集），所有权范围为当前认证用户。
- 上传签名 URL/form URL 有效期最多 **10 分钟**，且不得超过会话 `expires_at`；access URL/redirect Location 有效期最多 **30 秒**，与现有 file grant 的短时窗口保持一致。会话 `expires_at` 为创建时起 **24 小时**（配置可在安全范围内缩短，不可无限延长）；过期会话只允许 abort/GC/查询终态，不允许新签名或完成。上述时间均是服务端产生，客户端不能提交/延长。
- upload ID、file ID、snowflake 均由 Files/平台真实 ID 生成器产生；同一 `(owner_id, idempotency_key)` 的首次请求创建会话，成功/失败响应均不暴露其他用户或 bucket/key。

## 4. 对象 API 端点

所有外部端点均要求当前 Identity 会话；错误使用 Files 现有 `{"error":{"code","message","request_id"}}` envelope。请求/响应 JSON 使用既有的未知字段拒绝风格。

### 4.1 限制查询

- `GET /v1/object/part-limit?purpose=<purpose>` → `200 {"purpose","max_file_bytes","min_part_size","max_part_size","max_parts"}`。purpose 缺失/未知返回 `invalid_purpose`；认证失败遵循 Identity/Files 既有 401。该端点不返回 bucket、URL、凭据或对象 key。
- `POST /v1/object/part-size` body `{"purpose":"message","size":123}` → `200 {"purpose","size","part_size","part_count","max_file_bytes"}`；size 超过 purpose 上限返回 `payload_too_large`，非正整数/未知字段返回 `invalid_request`。

### 4.2 分片上传

- `POST /v1/object/multipart/initiate` body：

```json
{"purpose":"message","name":"video.mp4","size":6291456,"content_type":"video/mp4","idempotency_key":"upload-opaque-1"}
```

  - 服务端创建 `uploading` 的 Files 行和 `open` 的上传会话，真实初始化 MinIO multipart（对象 key 由 Files 派生，不返回给调用者）。成功 `201` 返回 `{"upload_id","file_id","purpose","mode":"multipart","state":"open","part_size","part_count","expires_at","max_file_bytes"}`。
  - 同 owner 同 `idempotency_key`、同 purpose/name/size/content_type/mode 的重试返回同一会话/当前状态，不创建第二个对象/会话：会话 open 时返回 open 视图；completed/aborted/failed 返回该终态视图；会话已过期返回 `upload_expired`；同一 key 但请求字段或 mode 冲突返回 `upload_idempotency_conflict`；不得返回其他用户的会话。请求指纹按 §9 的规范化算法计算。
  - 缺字段/未知字段/非法 name/purpose/size 拒绝且不产生 MinIO multipart 或 Files 行；MinIO 初始化失败按真实依赖错误处理，不产生可完成会话。
- `POST /v1/object/multipart/sign` body `{"upload_id":"123","part_numbers":[1,2]}` → `200 {"upload_id","parts":[{"part_number","method":"PUT","url","headers","expires_at"}],"expires_at"}`。`part_numbers` 为 1..256 个唯一整数（落在 1..part_count）；仅 owner 且会话 open 可签；URL 只对应此会话/分片与短 TTL，`headers` 是服务端要求的精确请求头（没有则空对象），不得把 MinIO 服务端凭据写入响应。会话 completed/aborted/expired 或分片越界返回稳定状态/参数错误，不生成可覆盖对象的 URL。
- `GET /v1/object/uploads/{upload_id}`（owner）→ `200 {"upload_id","file_id","purpose","mode","state","part_size","part_count","expires_at"}`。这是只读状态；不能读取其他用户会话，不能把 MinIO 原始 upload ID/凭据/object key 返回给客户端。
- `POST /v1/object/multipart/complete` body：

```json
{"upload_id":"123","parts":[{"part_number":1,"etag":"\"opaque-etag\""}]}
```

  - 由服务端向真实 MinIO 核对 ListParts/parts 的 ETag、大小、顺序与总数；必须恰好覆盖 1..part_count，缺片/重片/序号越界/大小或总大小与初始化声明不一致分别返回 `upload_incomplete`/`upload_part_conflict`，不得把不完整对象置为 ready。
  - 完成后对象大小、真实 sniffed content_type、图片安全/尺寸规则、缩略图/重编码（沿用现有 Files 行为）写入同一 `files` 行，`files.state=ready`，不新增第二份文件元数据；返回现有 `FileView`。完成操作不是消息绑定，不自动签发文件 grant 或写入 `file_references`；绑定仍由 8.x/10.5 的消息引用/verify 流程负责。
  - 已完成会话的重复 complete 返回同一 `FileView`（幂等），不得创建第二个对象/会话或将旧对象改为不同内容；已过期/取消会话返回 `upload_expired`/`upload_state_conflict`；未知上传/非 owner 不泄露存在性。
- `DELETE /v1/object/uploads/{upload_id}`：owner；open 会话调用真实 MinIO AbortMultipartUpload，Files 行进入既有删除/GC 路径；aborted/expired 的重复调用幂等（204/稳定成功），completed 会话拒绝删除 ready 文件（`upload_state_conflict`）；不能删除其他用户/其他文件的对象。

### 4.3 表单上传

- `POST /v1/object/form/initiate` body `{"purpose","name","size","content_type"?,"idempotency_key"}` → `201 {"upload_id","file_id","state":"open","method":"POST","url","fields","expires_at","max_file_bytes"}`。服务端生成受限 MinIO POST policy：固定服务器派生 key、精确/受限 size 范围、固定短 TTL；`fields` 必须原样作为表单字段提交，`url`/fields 不包含长期存储凭据，不接受客户端 `absolute`/任意 key/任意 `millisecond`。表单 initiate 的 `expires_at` 是本次 POST policy/fields 的到期时间（≤10 分钟且≤会话 `expires_at`）；会话到期时间由 `GET /v1/object/uploads/{upload_id}` 返回。同 key 同 payload 的 form initiate 重试在会话 open 时返回同一 upload/file 和新的短时 fields；过期返回 `upload_expired`，completed/aborted/failed 返回 `upload_state_conflict`，payload/mode 冲突返回 `upload_idempotency_conflict`。
- `POST /v1/object/form/complete` body `{"upload_id"}`：owner；检查真实对象存在、大小与声明一致、完成后的类型/图片规则，更新同一 Files 行并返回 `FileView`；重复 complete 幂等，缺对象返回 `upload_incomplete`，大小不符返回 `upload_part_conflict`，已过期返回 `upload_expired`；内容不符合 purpose/图片规则时失败会话和 Files 行进入清理路径（文件不转为 ready），不创建空/伪造 ready 文件。
- 表单上传不绕过 purpose/大小/安全位图限制，也不允许用同一 idempotency key 同时初始化 multipart 和 form 两份对象；两种模式共享同一会话/文件状态模型。

### 4.4 访问 URL 与重定向

- `POST /v1/object/access-url` body `{"file_id":"...","variant":"original|thumbnail"}`（variant 默认 `original`；未知值 400）→ `200 {"file_id","variant","url","expires_at"}`；仅 ready 文件，使用现有 Files 读取授权（owner/绑定/短时 grant/会话/当前状态），与 redirect 相同接受可选 `X-Syncwave-File-Grant` 头（非 owner/非绑定文件使用现有短时 grant）；无权限/不在当前授权范围返回既有 `file_not_found`/`file_unavailable`（不枚举存在性），grant 过期返回 `file_grant_expired`。URL 只对指定文件（和 variant）及 ≤30s TTL 有效；没有缩略图时 `thumbnail` 不得回退到原图或伪造成功。
- `GET /v1/object/redirect/{file_id}?variant=original|thumbnail`：Bearer + 可选 `X-Syncwave-File-Grant`；执行与读取内容相同的当前授权后返回 `302 Location`，Location 为短时签名 URL（≤30s）且 `Cache-Control: no-store`；未授权时不返回可绕过权限的 Location，不返回 MinIO 服务凭据。重定向是可选便利入口，现有 `/v1/files/{file_id}/content` 继续是 Files 代理读路径；两条路径的授权事实必须一致。
- 访问 URL 的 TTL、对象范围和 variant 必须由服务端产生；客户端不能指定 bucket/key/长期签名/过期扩展。新请求在成员移除、撤回、删除/清除或 grant 过期后按当前事实拒绝；已签发 URL 仅在自身短 TTL 内可能仍被使用，不能续期或转换为永久 URL。

## 5. 生命周期、清理与数据库计划（10.2+）

- **状态机**：`file_upload_sessions.state` 为 `open -> completed|aborted|expired|failed`；`completed` 是唯一可产生 ready Files 的终态。MinIO multipart upload/parts/ETag/对象字节是上传内容事实，Files SQL 会话是身份/状态/授权事实；Files 不把 MinIO 分片重复保存为可写第二事实。重启后通过会话中的 MinIO upload ID 查询/继续/abort，不得因为进程内存丢失而伪造完成或要求重新创建对象。10.3 中 open 且 `expires_at` 已过的会话由 API 按 effective expired 对外返回并拒绝新签名/完成；10.4 已由 `files-worker` 的 `gc_cycle` 将过期 open 会话真实 `AbortMultipartUpload`（`NoSuchUpload` 视为已清理）并清理 staging 后持久化为 `expired`，同时把 uploading 文件置为 `deleting` 交给既有文件 GC；清理失败保持 open/uploading 并由后续周期重试。
- **10.2 迁移（已实现 `0003_object_upload_sessions.sql`）**：新增独立前向迁移（建议 `0003_object_upload_sessions.sql`），只增加 `file_upload_sessions` 及必要索引，不修改已应用迁移/不改现有 `files` 行语义；严禁跨服务表访问：

  - 字段（10.2 已落地为 0003）：`upload_id bigint PRIMARY KEY`（与 Files 现有 Snowflake 生成器）、`file_id bigint NOT NULL UNIQUE`、`owner_id bigint NOT NULL`、`purpose text NOT NULL`、`mode text NOT NULL CHECK (multipart|form)`、`idempotency_key text NOT NULL`、`request_fingerprint text NOT NULL`（服务端对 mode/purpose/name/size/content_type 规范化请求计算的 SHA-256 hex；用于同 key 不同 payload 的幂等冲突判断，完成后仍可核对，且不在会话表复制 name/MIME/URL/key）、`storage_upload_id text`（multipart 必需，form 必须为空）、`declared_size bigint NOT NULL > 0`、`part_size bigint`、`part_count integer`（multipart 必须同时为正、form 必须同为 NULL）、`state text NOT NULL CHECK (open|completed|aborted|expired|failed)`、`expires_at timestamptz NOT NULL`、`created_at/updated_at timestamptz NOT NULL DEFAULT now()`；CHECK 覆盖 id 正数、purpose、mode/state、idempotency_key 1..64 字节、64 位小写 hex 指纹、declared_size>0、multipart/form 句柄与分片字段互斥；Unique `(owner_id,idempotency_key)`、`(file_id)`；索引 `(state, expires_at, upload_id)` 供 GC；无外键、无触发器、runtime 仅 DML，migrator 显式迁移。
  - 同一次上传在 `files` 中仍只有一行，上传中 `state=uploading`、完成后 ready；不增加与 `files` 竞争的 URL/MIME/大小/owner 字段副本。session 只保存上传控制/幂等（服务端请求指纹）/对象存储句柄；对象 key 继续只从 file_id/服务端用途目录派生，不受客户端 filename/name 控制，不保存客户端 URL。
  - 若实现选择把分片状态局部缓存在 Redis/内存，只能作为加速，不得替代 MinIO/PostgreSQL 的完成校验或重启恢复；本任务不要求 Files 新增 Redis/NATS 依赖。
- **GC/对账**：扩展现有 `files-worker` 的 `gc_cycle` 与孤儿对象扫描：过期 open 会话→真实 AbortMultipartUpload/清理派生对象→标记 expired/删除上传文件；aborted/失败会话使用同一清理和重试；已 ready/有有效引用/被 `file_references` 保护的文件必须保留。上传、未绑定宽限、释放宽限、周期/批量沿用/扩展现有 Files 配置（当前默认上传/未绑定 24h、释放 7d、周期 5min、批量 100），不得因对象 API 引入无限期孤儿；GC 必须真实删除 MinIO 无引用对象并留下可核对结果/失败重试，不能只删 DB 行。
- **消息引用/附件边界**：10.5/10.6/10.7 负责把消息/语音/视频/文件引用与对象完成结果绑定到 Files reserve/confirm/release 和 Files worker 对账；已接受未持久化消息必须按既有读穿路径保持引用保护，不能提前 GC；撤回/删除/清除/销毁后由业务授权拒绝 + Files 引用释放/宽限清理，其他消息/用户仍引用的对象不能误删。对象完成本身不创建消息引用、不签发读 grant、不改变 message content。10.5 已把 `image`/`voice`/`video`/`file` 附件接入同一路径（见 §11）；10.6 已完成既有 Files 全量回归（见 §12）；10.7 已完成真实 MinIO 容器停止/重启、取消、过期清理及权限矩阵（见 §13）。
- **崩溃/依赖**：MinIO 不可用/超时/5xx、PostgreSQL 提交失败、worker 重启、重复 complete/sign、崩溃在 Initiate/Complete/GC 之间都必须保留可恢复状态；不得把“对象暂时写了但 DB 未完成”报告为 ready，也不得把短暂依赖失败报告为空成功。清理失败进入可重试/可观察状态，不无限阻塞/静默丢失。

## 6. 错误码与 HTTP 语义

| code | HTTP | 语义 |
|---|---:|---|
| `invalid_request` | 400 | 请求字段/类型/范围、未知字段、非法 idempotency_key/parts 等 |
| `invalid_purpose` | 400 | purpose 非当前允许值 |
| `invalid_filename` | 400 | 展示文件名空/超长/非法 |
| `invalid_json` | 400 | JSON 语法/形状非法（沿用 Files 现有映射） |
| `file_empty` | 400 | size=0 |
| `payload_too_large` | 413 | 超过 purpose 大小/分片/表单限制 |
| `file_not_found` | 404 | 文件不存在、未 ready、无当前读取授权（沿用 Files，避免存在性枚举） |
| `file_unavailable` | 409/404 | 文件状态/引用当前不可用（沿用 Files 语义） |
| `file_grant_expired` | 401 | 短时 grant 过期（沿用 Files） |
| `upload_not_found` | 404 | upload_id 不存在或不属于当前用户（不泄露他人存在性） |
| `upload_expired` | 409/410 | 会话超过 expires_at，不能再签/完成；仅状态/清理可用 |
| `upload_state_conflict` | 409 | 在 completed/aborted 等终态上执行冲突操作，或非法状态迁移 |
| `upload_idempotency_conflict` | 409 | 同 owner idempotency_key 对应不同请求 payload/mode |
| `upload_part_conflict` | 409 | 分片序号/ETag/大小/总数不一致或重复提交冲突 |
| `upload_incomplete` | 409 | complete 时缺少必需分片或对象不完整 |
| `dependency_unavailable` | 503 | MinIO/Identity/PostgreSQL 等真实依赖不可用，未完成/未签发 |
| `internal_error` | 500 | 内部失败，不代表成功 |

认证失败/缺失沿用 Identity/Files 现有 401；未授权对象访问不返回 bucket/key/凭据或可绕过的 Location。上传成功/失败的分母、依赖错误和重复请求必须可核对；不得将 MinIO 依赖失败映射成 empty file/ready 或把未授权返回为成功空对象。

## 7. 验收与后续任务

- 10.1 只完成契约、验收计划和文档检查；真实实现由 10.2 迁移、10.3 对象上传/访问、10.4 对象授权/清理、10.5 消息附件引用、10.6 既有 Files 回归、10.7 MinIO 故障/重启/取消/过期验收承接。10.5/10.6/10.7 已完成，见 §11/§12/§13；其中 10.7 只覆盖本任务要求的 MinIO 故障/重启、取消、过期清理与访问控制，完整 OBJ-FAULT-01 的其他维度仍未执行。详细场景/证据规则见 [对象验收计划](openim-object-files-acceptance-plan.md)。
- 8.2/8.x 的语音/视频/文件/图片消息只能引用经 Files 校验的 file_id；8.10/8.16/10.5 的附件与消息读穿/引用释放必须复用本契约的同一 files/reference 事实，不能把对象 URL 写入消息。
- 不实现 Notifications/推送令牌/角标、客户端 UI、日志上传/清理或第三方供应商；不在本任务修改已应用迁移、服务数据库跨域边界或发布配置。需要清库、合并/重跑迁移、切 live、提交/推送/归档/部署时另取授权。

## 8. 10.2 实现状态（2026-12-18）

- 已新增 [0003_object_upload_sessions.sql](../../syncwave-rust/services/files/migrations/0003_object_upload_sessions.sql)：15 列、9 个 CHECK、2 个 UNIQUE、主键、`file_upload_sessions_gc_idx`、runtime 仅 DML；无外键/UUID/触发器；既有 `files`/`file_references` 行与 0001/0002 不改写。隔离真实 PostgreSQL 的 `syncwave_files` 迁移 1→1,2,3、列 26→41、索引 6→10、FK=0、files=104140、file_references=3426 保持不变、file_upload_sessions=0；`migration_contract` 3/3、`schema_contract` 1/1。证据见 [任务 10.2 REPORT](evidence/openim-im-parity/phase10/20261218-upload-sessions-migration/REPORT.md)。
- 10.2 当时 10.3-10.7 尚未实现；10.3/10.4/10.5/10.6 在后续实现（见 §9/§10/§11/§12），10.7 未实现。

## 9. 10.3 实现状态（2026-12-18）

- 代码与端点：新增 [s3.rs](../../syncwave-rust/services/files/src/s3.rs)（真实 MinIO SigV4 预签名/控制面：multipart initiate/list/complete/abort、受限 POST form policy、原图/缩略图短时 GET URL；不返回 MinIO 凭据或长期 URL）、[service.rs](../../syncwave-rust/services/files/src/service.rs)（对象业务、幂等、真实字节校验与 finalize）和 [store.rs](../../syncwave-rust/services/files/src/store.rs)（`file_upload_sessions` 持久化、会话/文件同事务完成、失败/取消转换），[http.rs](../../syncwave-rust/services/files/src/http.rs) 暴露 `GET /v1/object/part-limit`、`POST /v1/object/part-size`、`POST /v1/object/multipart/{initiate,sign,complete}`、`GET/DELETE /v1/object/uploads/{upload_id}`、`POST /v1/object/form/{initiate,complete}`、`POST /v1/object/access-url` 与 `GET /v1/object/redirect/{file_id}`。全部在既有 `external_auth` 后，JSON 未知字段与未知查询参数拒绝，错误保持 Files envelope。
- 请求指纹：`SHA-256("syncwave-files-upload-request-v1" || len(mode)||mode || len(purpose)||purpose || len(normalized name)||name || len(decimal size)||size || len(content_type_or_empty)||content_type)`，每个 len 为 u64 大端字节长度；字段为 mode、purpose、规范化展示名、十进制 size、content_type 提示（缺省为空）。同 key 不同 payload/mode 为 `upload_idempotency_conflict`；同 payload 重试复用会话并按 §4.2/§4.3 返回当前状态。对象 key 始终由 file_id 派生（`staging/{file_id}`、`original/{file_id}`、`thumbnail/{file_id}`），不接受客户端 key、bucket、hash、urlPrefix 或 URL。
- multipart：part-size 按 5MiB 最小分片、message/moment 最多 5 片、sticker/room_avatar 最多 1 片；签名分片 URL TTL ≤10 分钟且不超过会话剩余有效期；complete 要求唯一覆盖 1..part_count，向 MinIO ListParts 校验真实分片号/大小/ETag，缺片/重复/越界/大小或 ETag 不符分别返回 `upload_incomplete`/`upload_part_conflict` 且保持会话 open 便于补片。MinIO complete 后验证 staging 真实大小，再按现有 `images::inspect` 规则验证真实字节/安全位图/缩略图/moment 重编码，并与单请求上传共享同一检查逻辑；`files` 行转 ready 和会话转 completed 在同一 PostgreSQL 事务内完成，提交后才清理 staging。若 MinIO 已 complete 而 Files PostgreSQL 尚未 finalize（进程中断/并发窗口），重试可从精确大小的 staging 对象恢复。
- form：POST policy 绑定 `$bucket`、精确派生 `$key`、精确文件大小区间、短 TTL 与签名字段；complete 校验真实对象存在与大小，缺失保持 open，大小不符返回 `upload_part_conflict`，内容规则与 multipart/单请求上传一致，内容非法时失败会话并让 Files 行进入清理路径；成功写同一 files 行与会话 completed，重复 complete 返回同一 `FileView`。
- 访问 URL/redirect：复用当前 Files read 授权（owner-unbound 或短时 grant，access-url/redirect 均支持可选 `X-Syncwave-File-Grant` 头），只对 ready 文件；thumbnail 仅安全位图且已有缩略图，不回退原图；原图/缩略图 GET 预签名 TTL 30 秒；redirect 返回 302 与 `Cache-Control: no-store`，拒绝时不返回 Location，响应不含 MinIO 凭据。
- 状态/取消：`GET /v1/object/uploads/{upload_id}` 仅 owner；过期 open 会话对外为 expired；sign/complete/过期 initiate 返回 `upload_expired`（实现选择 HTTP 410）；DELETE 对 open/expired 执行真实 AbortMultipartUpload/删除 staging 并保持幂等，completed/failed 返回 `upload_state_conflict`；aborted/expired 的重复 DELETE 为幂等成功。持久化 expired、过期会话 GC 与清理重试由 10.4/10.7 的真实 MinIO/PG 证据覆盖（见 §10/§13）。
- 实现者自测证据：真实 PostgreSQL 17 + MinIO + Redis + Identity；[object_upload_integration](../../syncwave-rust/services/files/tests/object_upload_integration.rs) 7/7（multipart 成功/重启恢复/MinIO 先完成后的恢复/缺片/错误 ETag/尺寸不符/重复 complete/表单真实 POST policy/access URL/grant/取消/过期）与 [object_api_http_integration](../../syncwave-rust/services/files/tests/object_api_http_integration.rs) 1/1（真实 Bearer 认证的完整 HTTP 路由）；既有 `upload_download_integration` 2/2、`schema_contract` 1/1、`migration_contract` 3/3、Files unit 29/29；workspace check/fmt/clippy exit 0。没有 mock；见 [任务 10.3 REPORT](evidence/openim-im-parity/phase10/20261218-object-uploads/REPORT.md)。
- 10.3 当时 10.4-10.7 尚未实现；10.4/10.5/10.6 在后续实现（见 §10/§11/§12），10.7 的 MinIO 故障/重启/取消/过期验收与完整并发/性能预算仍未实现；全局 GC worker 套件在共享隔离库上受既有无关行影响，不作为本轮通过证据。最终独立验收未执行。

## 10. 10.4 实现状态（2026-12-18）

- **过期上传会话 GC**：`files-worker` 的 `gc_cycle` 在文件 GC 前按 `(state, expires_at, upload_id)` 索引与批量上限选择过期 open 会话；逐个在短事务中重新锁定并核对（`FOR UPDATE SKIP LOCKED`，跳过已完成/已取消/未过期/正在并发处理的会话），真实调用 MinIO `AbortMultipartUpload`（`NoSuchUpload` 视为已清理；表单无 multipart）并删除派生 `staging/{file_id}`。成功后同一事务将会话置为 `expired`、将仍为 uploading 的文件置为 `deleting`，由既有文件 GC 清理对象和行；任一步真实 MinIO/数据库失败则回滚并保持 open/uploading，下一周期重试。`GcReport.sessions_expired/sessions_deferred` 与日志记录结果；未过期会话、正在上传分片、引用保护和其它用户对象不受影响。
- **孤儿对象**：沿用既有 `orphan_sweep` 与文件 GC；真实临时 PostgreSQL（完整 migrations）+ 真实 MinIO 测试验证 staging/original/thumbnail 无 `files` 行对象清理、unmanaged 前缀保留、过期会话清理、active 上传保留、有效 `file_references` 的 ready 文件保护，以及重复 GC 幂等。`aborted/failed` 的对象由既有 `deleting` 文件路径清理；终态会话行保留用于幂等状态查询，本任务不新增会话行保留期限或删除策略。
- **对象访问授权/URL 有效期**：保持 10.3 的 Identity `sessions/verify`、owner-unbound、ready 与短时 grant 检查。新增真实测试：
  - 真实 Collaboration `/v1/file-grants` 对真实持久化消息签发 grant → 当前成员经真实 Files `/v1/object/access-url` 与 `/redirect` 读取真实 MinIO 对象；成员移除后不再签发 grant、Files 无 grant 返回 404 且 redirect 无 Location；撤回消息后对成员停发 grant 并产生 `file.reference.released` outbox（Files worker/引用路径继续按现有确认/释放边界处理）。
  - 真实 Identity 会话登出后，新 access-url/redirect/uploads/part-limit 请求全部 401；已签发 ≤30s URL 仅能在其自身 TTL 内使用且不能被 Files 续期；重新登录后新会话恢复 owner 访问。缺失 token 为 401。
  - Files 签发 access URL 的 `expires_at` ≤30s；同一真实 MinIO 控制客户端用 2s 预签名 GET，等待 3s 后得到 403，重新请求 Files 获得的新 URL 可用。
  - 真实 reserve+confirm 绑定的文件：owner 与非 owner 均需当前 grant；过期 grant 返回 `file_grant_expired`；错误用户/错误 purpose 拒绝；引用释放后无 grant 仍拒绝；仍有效的旧 grant 只在自身短 TTL 内可用（契约 §3 的短 TTL 边界）。
- **边界**：Files 不回调 Collaboration；当前成员/消息事实由 Collaboration 的 file-grants 签发方判定，Files 按当前身份、ready/owner/绑定与短时 grant 执行。已签发 grant/URL 在 ≤30s TTL 内可能继续有效，不能续期。**消息用户删除/清除/物理删除/销毁对应接口尚属 8.6/8.18/7.7 等未实现任务，因此这些动作后的对象拒绝未在本轮伪造为已验证；本轮验证了现有撤回、成员移除、会话撤销、绑定/引用释放与授权/URL 过期路径。**消息附件引用读穿/确认/释放已在 10.5 实现（见 §11）；10.6 已完成既有 Files 全量回归（见 §12），10.7 已完成本任务要求的 MinIO 故障/重启、取消、过期清理与权限矩阵（见 §13），但完整 OBJ-FAULT-01 的 PostgreSQL/worker 崩溃、超时/5xx 与性能/并发/EXPLAIN 仍未完成。
- **测试与证据**：隔离真实依赖为 PostgreSQL 17.11、MinIO RELEASE.2025-07-23T15-54-02Z、Redis 7.4.11、Identity、NATS 2.11（JetStream，项目 ACL 配置与既有测试数据卷）、当前 Files server 二进制与真实 Collaboration router；无 mock。新增 [Files session cleanup 测试](../../syncwave-rust/services/files/tests/session_cleanup_integration.rs) 2/2、[Files 授权测试](../../syncwave-rust/services/files/tests/object_authorization_integration.rs) 2/2、[Files 授权 HTTP 测试](../../syncwave-rust/services/files/tests/object_authorization_http_integration.rs) 1/1、[Collaboration 对象授权测试](../../syncwave-rust/services/collaboration/tests/object_grant_integration.rs) 1/1；Files unit 29/29；既有 `object_upload_integration` 7/7、`object_api_http_integration` 1/1、`upload_download_integration` 2/2、`schema_contract` 1/1、`migration_contract` 3/3 回归通过；workspace check、Files/Collaboration scoped fmt、Files clippy 通过。Collaboration 目标 clippy 退出 0，但其既有 lib 的 19 个警告与本任务无关，新测试无警告。**跨服务对象授权测试使用测试 fixture 直接插入标准 messages/rooms 行，未启动新消息发送/持久化 Worker，不替代 10.5/10.6 的真实消息主链 E2E。**完整 Files integration/NATS/GC/reference 套件、每端点 20 次/1/5/10 并发/性能/EXPLAIN 预算与最终独立验收未执行。证据见 [任务 10.4 REPORT](evidence/openim-im-parity/phase10/20261218-object-authorization-cleanup/REPORT.md)。

## 11. 10.5 实现状态（2026-12-18）

- **类型与绑定**：`Collaboration` 的 `is_file_content_type` 与 `validate_message_content` 接受 `voice`/`video`；`Files` 的 `message` reserve 接受 `voice`/`video`。消息内容仍是现有规范单键 JSON `{"file_id":"<snowflake>"}`，接受后按既有 `message_accept` 路径在返回 ACK 前调用真实 Files reserve；读穿/verify、`/v1/file-grants`、撤回后的 `file.reference.released` outbox 与 Files worker 确认/释放代码路径不新增第二套接口或事实源。
- **Files use_kind 与授权**：`message` 的 `image|voice|video|file|sticker` 均以 `owner` basis 校验；`voice`/`video` 对应 `(purpose=message, safe_bitmap_required=false, owner_required=true)`，即要求 Files 行 purpose 为 `message` 且操作者是 owner，不要求安全位图。当前语音/视频上传字节按 Files 既有通用消息文件处理（`application/octet-stream`），不在 10.5 新增音频/视频 MIME、时长、转码或媒体安全规则；这些属于 8.2/11.x 的后续内容能力，不因本次 token 接受而宣称完成。
- **主链阶段验证**：新增 [file_attachment_pipeline_integration.rs](../../syncwave-rust/services/collaboration/tests/file_attachment_pipeline_integration.rs)（integration feature、显式 `--ignored`，要求全新 NATS JetStream 与当前 workspace 二进制；真实 Identity/PostgreSQL/Redis/NATS/MinIO/Files server、真实 `collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`files-worker`，无 mock）。测试并发发送 `image`/`voice`/`video`/`file` 各 2 条消息（8 条），分阶段：
  - 仅发送、不启动消息 worker：8 条 Files message 引用均为未确认；`/internal/v1/file-references/verify` 与 `/v1/file-grants` 均因 accepted marker 未解析返回 **503**（`message_state_unavailable`）。
  - 启动真实 `files-worker`（reconcile horizon 1s、GC grace 30d）：worker 调用真实 verify，日志出现 `files_verify_unavailable`（本次捕获为 `pending=13`，含本次 8 条及隔离共享库既有 5 条未确认引用）；等待后 8 条引用仍全部保留、PostgreSQL 仍无对应消息。
  - 仅启动真实 `collaboration-msgtransfer`：verify 返回 200 且全部 active；成员经真实 `/v1/file-grants` 获得 grant，经真实 Files `/v1/files/{file_id}/content` 读取到与上传字节一致的内容；PostgreSQL 仍无消息，引用仍未确认。
  - 启动真实 `collaboration-msgpersist`、`collaboration-outbox`、第二个 `files-worker`（长 reconcile horizon，仅由事件驱动）：消息落库、outbox 发布 8 个 `file.reference.confirmed`、Files 引用全部确认；先并发撤回每种类型各 1 条，4 条引用被释放且另 4 条仍确认，再并发撤回剩余消息，全部 `file.reference.released` 发布且 8 条引用清空；所有消息进入撤回态且内容清空。
- **Files 侧与回归证据**：新增 [message_attachment_reservation_integration.rs](../../syncwave-rust/services/files/tests/message_attachment_reservation_integration.rs) 1/1（真实 PostgreSQL/MinIO，验证 image/voice/video/file reserve、voice/video 非 owner 与错误 purpose 拒绝、引用行未确认）；Files unit 30/30（含 `message_attachment_reserve_shapes_include_voice_and_video`），Collaboration unit 54/54；`upload_download_integration` 2/2、`schema_contract` 1/1、`migration_contract` 3/3 回归通过；workspace check、Files/Collaboration scoped fmt、Files clippy、Collaboration 新测试目标 clippy 通过（其既有 lib 的 19 个警告与本任务无关，新测试无警告）。证据见 [任务 10.5 REPORT](evidence/openim-im-parity/phase10/20261218-message-attachments/REPORT.md)。
- **边界**：本任务只覆盖默认历史/持久消息主链上的文件附件接受、Redis 读穿、outbox 确认、撤回释放与逐消息引用隔离；被 Options 分类为临时/仅在线的文件消息完整预留/确认/释放生命周期未在本轮覆盖（仍属 8.2/8.3 及既有 pipeline 规格边界）。8.2 的其余消息类型/内容元数据、8.6/8.18/7.7 的消息删除/清除/物理删除/销毁接口、客户端附件 UI/媒体能力尚未实现。并发为功能并发（8 条同时发送、两轮各 4 条同时撤回），未执行每端点 20 次调用、1/5/10 并发档、性能/P50/P95/P99、EXPLAIN 或最终独立验收。E2E 使用共享隔离 PostgreSQL 与 Files 库（按本次消息 ID 过滤断言，既有无关行保留）；NATS 为重建的空流；开发过程中的非证据运行曾排空该隔离库既有 pending outbox，最终捕获运行开始时 pending outbox=0。既有 Files 全量集成/NATS/GC/reference 套件已由 10.6 完成（见 §12）；MinIO 故障/重启由 10.7 完成（见 §13）。

## 12. 10.6 实现状态（2026-12-18）

- **回归环境**：新建隔离 PostgreSQL 17.11 容器（`syncwave-jw-regression-106-postgres`），创建全新的 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色、fixture admin，并执行当前 Files 3 个迁移和 Collaboration 11 个迁移；开始时 Files 行/引用数和 Collaboration pending outbox 均为 0。新建专用 NATS 2.11.17 容器/卷，从空流创建全部项目 stream/消费者。MinIO/Redis/Identity 复用既有隔离任务容器；Identity 的旧隔离库只用于真实注册/登录，不参与 Files/Collaboration 事实。无 mock，未触碰 live 或并行 social-it 栈。
- **Files 全量回归**：`cargo test -p syncwave-files --features integration --locked -- --test-threads=1` 在空 Files DB/空 NATS 上通过：unit 30/30，integration 32/32，覆盖 `upload_download` 2、`object_upload` 7、`object_api_http` 1、`object_authorization` 2、`object_authorization_http` 1、`session_cleanup` 2、`gc_worker` 4、`reference_lifecycle` 2、`nats_events` 3、`sticker_favorites` 3、`migration_contract` 3、`schema_contract` 1、`message_attachment_reservation` 1；零宽限 GC、孤儿清理、NATS 事件/ACL/DLQ 和迁移/权限测试均在全新最终 schema/数据上通过。完整日志见 [任务 10.6 REPORT](evidence/openim-im-parity/phase10/20261218-files-regression/REPORT.md)。
- **Collaboration 当前回归**：当前 `files_integration` 群头像创建/房间头像设置/替换/清空与 Files verify 用例 2/2，`object_grant_integration` 1/1；真实 `collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox`、`files-worker` 进程驱动并显式运行的 `outbox_files_e2e` 1/1（消息引用确认/撤回、头像 confirm/replace/clear、解散 scope）和 `favorites_outbox_e2e` 1/1（Sticker 来源消息→收藏→outbox 确认/取消/重加/来源撤回/scope 保留收藏）；Collaboration unit 54/54 通过。真实 worker 日志可见 outbox 批次与 Files `files_reference_event_applied`/`files_scope_event_applied`。
- **旧同步套件边界**：`files_integration` 与 `stickers_integration` 中仍有切换前同步 ACK/`room_seq`/消息立即可见断言，不能作为当前异步主链的通过证据；本轮仅选取其中不依赖该旧假设的当前头像/收藏状态用例，Sticker 来源与文件消息由当前 ignored worker E2E、`object_grant_integration` 和 10.5 分阶段文件消息 E2E 验证。这些旧用例的显式重写仍按 message-pipeline 验收计划的记录作为后续事项，不被本轮通过项抵消。
- **边界**：10.6 不新增生产 Rust 代码、迁移或运行时依赖；10.6 本身未执行 10.7 的 MinIO 故障/重启、每端点 20 次/1/5/10 并发/性能/EXPLAIN、8.6/8.18/7.7 删除/清除/销毁 API 或最终独立验收（10.7 的 MinIO 实测结果见 §13）。事件驱动 E2E 中 Files worker 的 Collaboration/Social verify 配置为未调用的占位值（reconcile horizon 7 天）；真实 verify 由当前 Collaboration 头像/对象授权测试、Files 引用生命周期测试和 10.5 管线验证。

## 13. 10.7 实现状态（2026-12-18）

- **实现范围**：新增默认 ignored 的 [minio_fault_restart_integration.rs](../../syncwave-rust/services/files/tests/minio_fault_restart_integration.rs) 与 Cargo target；新增宿主机协调脚本 [run-minio-fault-restart.sh](evidence/openim-im-parity/phase10/20261218-minio-fault/scripts/run-minio-fault-restart.sh)。测试不持有 Docker 权限，只通过共享的同步请求/应答文件请求协调器停止/启动**隔离的真实 MinIO 容器**；运行命令为 `cargo test -p syncwave-files --features integration --locked --test minio_fault_restart_integration -- --ignored --test-threads=1 --nocapture`。该测试不会在普通测试套件默认运行。未修改生产 Rust 代码、迁移或依赖。
- **真实依赖与环境**：协调器在 `syncwave-jw-isolated` 网络上停止/启动 `syncwave-jw-minio`；该容器先真实可用、停机期间连接失败、重启后端口重新就绪。测试使用真实 `PostgreSQL 17.11`（新隔离 `syncwave-jw-regression-107-postgres` 的全新 Files 库/角色与 3 个当前迁移）、`NATS 2.11.17`、真实 Identity 注册/登录、真实 Files HTTP router/`FilesService`/`S3Client` 和真实 MinIO bucket；GC 通过生产代码 `worker::gc_cycle` 执行。无 mock、无内存替身，未触碰 live 或并行 social-it 栈；完成后 107 回归容器均停止。
- **停机期间故障矩阵**：真实 multipart initiate 返回 HTTP 503 `dependency_unavailable`；已上传分片的 complete 返回 503 且会话保持 `open`、文件保持 `uploading`；form complete 返回 503；owner content 读取返回 503；owner DELETE 取消返回 503 且会话保持 `open`；过期会话 GC 结果为 `sessions_expired=0`、`sessions_deferred=1`，会话保持 `open`。这些结果没有产生伪造 ready、空对象成功或丢失会话。
- **重启后恢复矩阵**：已失败的 multipart initiate 重试返回 201；complete 返回 200 且真实字节与上传 PNG 一致；form complete 返回 200 且真实字节一致；abort 返回 204，会话变为 `aborted`，真实 MinIO `list_parts` 返回 `NoSuchUpload`；过期会话 GC 结果为 `sessions_expired=1`、`sessions_deferred=0`，会话变为 `expired`，真实 MinIO multipart 已被清理；既有 ready 文件重新可按当前授权读取。测试完整通过 **1/1**（约 26 秒）。
- **访问控制断言**：停机期间 6 次、重启后 3 次，共 **9** 个未授权/未认证请求（无 token、另一用户读取内容/上传状态/access-url、另一用户 abort/form complete）全部按预期返回 401/404，`unauthorized_denied_requests=9`、`unauthorized_successes=0`。同时定向复跑真实授权测试：`object_authorization_integration` 2/2（短时 URL 过期后 MinIO 403、绑定/过期/错误 grant）、`object_authorization_http_integration` 1/1（真实 Identity 会话撤销/已签发 URL TTL）和 `object_api_http_integration` 1/1；全部权限断言通过。
- **取消与过期回归**：除停机/恢复内嵌断言外，定向复跑 `object_upload_integration` 7/7（含 abort/过期幂等与拒绝新工作、multipart 重启及 MinIO-complete/DB-finalize 恢复）、`session_cleanup_integration` 2/2（含真实 MinIO 失败后重试）和 `gc_worker_integration` 4/4；`upload_download_integration` 2/2、Files unit 30/30 通过。workspace check、Files/Collaboration scoped `cargo fmt -- --check`、Files `clippy --features integration --tests` 退出 0。
- **边界**：本任务覆盖 10.7 明确要求的 MinIO 容器故障/重启、上传取消、过期清理和访问控制；未执行完整 OBJ-FAULT-01 的 PostgreSQL 故障/重启、Files server/worker 进程崩溃、超时/5xx 系统性注入，也未执行每端点 20 次真实调用、1/5/10 并发档、性能/EXPLAIN 或最终独立验收。GC 由集成测试中的生产 `worker::gc_cycle` 调用，不是本任务独立的长驻 worker 容器验收。上述未执行项不能由本轮通过项抵消。完整证据与矩阵日志见 [任务 10.7 REPORT](evidence/openim-im-parity/phase10/20261218-minio-fault/REPORT.md)。
