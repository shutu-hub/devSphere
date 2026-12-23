# 同频对象/文件能力验收计划（任务 10.1）

日期：2026-12-18（Asia/Shanghai）；对应 [tasks](../../openspec/changes/im-core-capabilities/tasks.md) 10.1（计划冻结）；配套 [对象契约](im-object-files-contract.md)、[OpenSpec im-object-files](../../openspec/changes/im-core-capabilities/specs/im-object-files/spec.md)、[既有 Files 验收计划](im-files-acceptance-plan.md)、[消息契约](im-messages-contract.md) 和 [总体验收计划](im-core-capabilities-acceptance-plan.md)。

状态：**10.1 计划冻结；10.2 upload session 0003 迁移已实现并通过真实 PostgreSQL 验证；10.3 对象 API（multipart/form/访问 URL/重定向）已实现并通过真实 Identity/PostgreSQL/MinIO HTTP 与集成测试；10.4 对象访问授权/URL 有效期/真实成员移除与撤回后的 grant 拒绝/过期会话与孤儿对象清理已实现并通过真实 Files/MinIO/Identity/Collaboration 验证；10.5 消息图片/语音/视频/文件附件绑定到 Files 引用与主链读穿/确认/释放已实现，并通过真实 Redis/PostgreSQL/NATS/Files/MinIO/Identity 与真实消息 worker 分阶段验证；10.6 Files 上传/授权/verify 全量回归与当前房间头像/Sticker 来源/文件消息回归已完成，并通过全新隔离 Files/Collaboration 数据库、空 NATS 流、真实 Identity/MinIO 与真实消息/Files worker 验证；10.7 真实 MinIO 容器故障/重启、上传取消、过期清理与访问控制矩阵已完成，并通过真实隔离 Files/Identity/PostgreSQL/MinIO 验证**。完整 OBJ-FAULT-01 的 PostgreSQL/worker 崩溃、超时/5xx、性能/并发/EXPLAIN 与最终独立验收仍未完成；用户删除/清除/物理删除的文件授权与 Sticker 来源读穿已由 8.6/8.7 验证；8.18 最终收口、8.2 媒体与销毁/WS 墓碑传播仍未验证。本计划不代表对象能力已通过。

**8.7 后续验证（2026-12-19）**：真实隔离 150 栈（15 个容器、PostgreSQL 17.11/Redis 7.4.11/NATS 2.11.17/MinIO、Files Worker/搜索 Worker/消息主链/双 Gateway）上，真实 HTTP E2E 已验证 OBJ-REF-02 的 8.6/8.7 新增动作：B 用户删除/clear 后 file-grants 对 B 为空、C 仍可签发，C 经 Files access-url/redirect 读取成功，B 无 grant 时 404；物理删除后 A/C grant 均为空、Files 真实释放引用、Outbox 释放事实存在；用户删除不释放共享引用；Sticker 来源在用户删除/clear/物理删除及 Redis pending 缓存路径均按当前可见性拒绝；同步墓碑元数据与 B 的清除后视图已核对。已签发 ≤30s grant/URL 仍按本契约不续期、不追溯撤销。详见 任务 8.7 REPORT。

## 1. 范围与证据规则

- 覆盖  `third.proto` object 能力对应的最终端点和生命周期：分片大小/限制查询、multipart initiate/sign/complete、form initiate/complete、access URL、redirect、状态/取消、过期/孤儿清理；同时验证既有 Files 上传、metadata/content/thumbnail、grant、reserve/confirm/release、群头像/Sticker/Moment 边界和 GC 回归。
- 使用真实 PostgreSQL 17、真实 MinIO（私有 bucket/最小权限服务用户）、真实 Identity/Files，涉及消息附件时使用真实 Collaboration 消息/引用/Outbox/Worker；禁止 mock、内存文件服务、固定成功、假 MinIO 结果或只测 JSON 不测真实字节。
- 测试记录 revision、迁移版本、purpose/大小/对象字节 SHA-256、file/upload ID、ETag/part size/count、会话过期/重启时间、HTTP 状态/错误码、MinIO 实际对象/分片状态、SQL/约束/GC 结果和成功/失败分母。不得记录 MinIO 凭据、长期 URL、token、DSN 或隐私人文件内容；测试文件必须由本任务生成/可清理。
- 每个新公开接口至少 20 次真实调用（合法/非法/重复/跨用户/缺依赖）；写入/complete/redirect/grant/GC 等核心路径按 1/5/10 并发档采样，保存 P50/P95/P99、吞吐、错误、资源、SQL/锁/连接；精确 JSON 门槛沿用 [验收标准](acceptance-standard.md) 和既有 Files 计划，文件字节传输单独测首字节/吞吐/取消/失败，不用大文件传输时长冒充 JSON P99。
- 最终独立验收由未参与实现的新 Agent 执行；实现者自测通过不等于最终验收。所有未执行/环境不可用项保持 `blocked`，不得被其他项抵销；不授权提交/推送/归档/部署/清库/切 live。

## 2. 需求映射

| OpenSpec Requirement | 验收场景 |
|---|---|
| 对象上传能力的完整性与幂等 | OBJ-LIMIT-01、OBJ-MULTI-01/02/03、OBJ-FORM-01/02、OBJ-IDEM-01、OBJ-RESTART-01 |
| 对象访问控制、签名与生命周期 | OBJ-ACCESS-01/02、OBJ-REDIRECT-01、OBJ-CLEAN-01/02、OBJ-FAULT-01 |
| 消息附件与文件引用的生命周期一致 | OBJ-REF-01/02/03、OBJ-E2E-01 |
| 既有 Files 能力与所有权边界保持 | OBJ-REG-01/02、OBJ-BOUND-01、OBJ-FAULT-01 |

## 3. 可执行场景

### 3.1 限制、初始化与分片

- **OBJ-LIMIT-01**：真实身份下按 `message|moment|sticker|room_avatar` 查询 `part-limit`/`part-size`：返回 `max_file_bytes/min_part_size/max_part_size/max_parts` 与服务端计算的 `part_size/part_count`；25MiB 上限、5MiB 下限、零/负/超限/未知 purpose/未知字段按契约拒绝；不同 purpose 不能互相绕过上限。响应不含 bucket/key/凭据。
- **OBJ-MULTI-01**：真实 MinIO multipart 初始化、sign、上传真实分片、complete：对象字节 SHA-256/大小与预期一致，Files 行转 ready，真实 sniffed 类型/尺寸/缩略图（符合 purpose 时）与现有单请求上传一致；返回 FileView，file/upload ID 与 DB/MinIO 实际一致。
- **OBJ-MULTI-02**：真实 MinIO 缺片、part_number 越界/重复、ETag 不匹配、总大小不符、未初始化/错误 upload ID、非 owner、未知字段都拒绝；缺片/失败不产生 ready Files，不产生可读对象；之后合法补全/重试按会话状态成功或给出稳定冲突。
- **OBJ-MULTI-03**：初始化后重启 Files server/worker（真实容器/进程重启），已上传的真实 MinIO 分片仍能通过会话/upload ID 继续 sign/complete 或 abort；重启不丢失会话状态、不把未完成对象变 ready；服务不能只依赖进程内存。
- **OBJ-FORM-01**：真实 MinIO POST form policy 完成真实文件上传，服务端校验固定 key/大小/真实字节后返回 ready FileView；缺对象、对象大小与声明不符、过期 policy、再次使用旧 policy、错误文件字段/名称都拒绝，无伪造 ready。
- **OBJ-FORM-02**：form 与 multipart/单请求上传在相同 purpose/大小/安全位图规则、purpose 限制、缩略图/编码、真实对象字节清理上行为一致；form 不接受客户端绝对 key/任意有效期/任意 contentType 权威。
- **OBJ-IDEM-01**：同一 owner 的 initiate 重试（同 payload 同 `idempotency_key`）返回同一 upload/file，不创建第二个 MinIO multipart/文件行；不同 name/size/purpose/mode 同 key 返回 `upload_idempotency_conflict`；completed complete 重试返回同一 FileView；abort 重复调用幂等；并发 initiate/complete 不产生竞争对象/重复 ready。

### 3.2 访问、签名、重定向与权限

- **OBJ-ACCESS-01**：真实 message/room_avatar/sticker_favorite 场景下，合法用户先取得对应 `file-grants`，再经 `POST /v1/object/access-url` 和 `GET /v1/object/redirect/{file_id}` 读取真实对象；对象字节与 Files 内容一致；`variant=thumbnail` 只在有安全缩略图时成功。
- **OBJ-ACCESS-02**：错误用户/缺失 token/缺失 grant/过期 grant/成员被移除/消息撤回/清除/删除/销毁/文件未 ready/无缩略图/走错 variant 均拒绝或返回 Files 既有不可用语义；redirect 未授权不返回可绕过的 Location；已签发 URL 只在自身 ≤30s TTL 内有效，过期后必须重新授权；access URL/redirect 的 Location 不暴露长期 MinIO 凭据或 bucket 列表。
- **OBJ-REDIRECT-01**：真实 HTTP 302 的 Location 指向受限短时对象 URL，`Cache-Control: no-store`；Files 代理 `/v1/files/{file_id}/content` 与 redirect 在相同当前授权事实下结果一致，授权失败时两者一致拒绝；不把内部 MinIO 服务端点/凭据写入响应体、错误、CORS 或日志。
- **OBJ-BOUND-01**：验证对象 API 不接受 `urlPrefix/hash/name-as-key/absolute/millisecond`、跨用户 upload/file ID、伪造 grant purpose、直接 MinIO key 或长期 URL；Files/其他服务不能通过对象 API 或直接访问表绕过 owner/purpose/引用/授权边界。

### 3.3 生命周期、清理和消息引用

- **OBJ-CLEAN-01**：真实 MinIO 下 abort、会话过期、GC 周期/批量、孤儿对象扫描、worker 重启/重试：无引用对象/分片被真实清理，Files 行/会话状态可核对；有有效 `file_references` 的 ready 文件、已绑定头像/Sticker/Moment 不被误删；GC 失败保持可重试/可观察，不无限阻塞或删除有引用对象。
- **OBJ-CLEAN-02**：对象 API 完成但未绑定的上传按既有宽限清理；完成失败/进程崩溃在 Initiate/Complete/GC 之间留下可恢复状态；过期会话不能继续签名/完成，只能 abort/GC/查询终态；重复清理幂等且不误删其他用户对象。
- **OBJ-FAULT-01**：真实 MinIO 停止/重启、超时、5xx、PostgreSQL 故障/重启、Files server/worker 崩溃：Initiate/Sign/Complete/Form/Access/Redirect 按稳定错误失败或恢复；不产生 ready 假象、空对象成功、永久 URL 或丢失会话；故障恢复后合法会话/清理可继续，消息主链不被离线对象故障错误宣称成功。
- **OBJ-REF-01**：文件消息已接受但尚未 PostgreSQL 持久化时，通过真实消息引用/verify 读穿保留合法引用；Files Worker 不提前释放/GC；持久化后真实 `file.reference.confirmed`/引用对账确认，可读取/授权一致。
- **OBJ-REF-02**：消息撤回、用户清除/删除、物理删除、销毁/保留到期后，授权/access URL/redirect 按当前事实拒绝；Files 引用释放与宽限清理异步收敛，其他消息/用户对同一文件的有效引用不被误删；消息历史/搜索/同步不复活已清除/删除文件附件。
- **OBJ-REF-03**：真实消息发送/持久化/引用确认/Files worker/GC/查询的失败与重试（Redis/NATS/PG/MinIO 短暂不可用）最终收敛，不造成文件永久失联、越权可读或引用提前释放；10.5/10.6/10.7 需保存原始事件、重试、SQL 和对象状态证据。

### 3.4 既有 Files 与所有权回归

- **OBJ-REG-01**：真实 `POST /v1/files` 单请求上传、metadata/content/thumbnail、grant 验证、Range/缓存/安全头、room_avatar、Sticker/Moment 来源和现状 GC 全部回归；对象 API 新增不改变既有小文件路径/响应/权限/宽限。
- **OBJ-REG-02**：真实 Files 引用 reserve/confirm/release、Files worker 对账、`file.scope.released`、Sticker favorite、Moment cover 和对象 GC 边界回归；对象 upload session 不能成为绕过引用/授权的第二条可写事实。
- **OBJ-E2E-01**：真实用户/房间/文件消息的端到端对象上传（multipart 与 form 至少各一条）→ Files ready → 消息发送/持久化/引用确认 → grant/access URL/redirect 读取 → 撤回/删除/清理；记录所有真实依赖、字节 SHA、权限拒绝和恢复证据。完整 Electron/Web UI 由 11.x 另行验收，不在此冒称 UI 通过。

- 8.2 媒体后续验证（2026-12-19）：Files `0005_media_duration.sql` 增加可空正数 `files.duration_ms`；message 上传真实探针支持 WAV/MP3/Ogg/M4A/AMR/FLAC 与 MP4/WebM，`FileView`/metadata 返回 `duration_ms`；`message` reserve 的 voice/video 要求真实容器与正时长。真实隔离 151 栈验证 5 个真实样本（MP3 261ms、OGG 438ms、M4A 3530ms、MP4 4600ms、WebM 5315ms）、5 类附件消息、13 项非法/use_kind 不匹配无副作用与幂等/冲突；详见 任务 8.2 完成报告。本轮未重跑 Files 全量迁移/schema 合约或性能/并发/EXPLAIN；那些仍由 12.7/后续 Files 任务负责。

## 4. 退出条件与预算

- 10.1 只要求契约/验收计划和文档/来源核对通过，不把计划覆盖当作 10.2-10.7 实现或验证；10.2 已完成 `0003_object_upload_sessions.sql` 前向迁移并通过真实 PostgreSQL 迁移/约束/升级保留/无外键/runtime 权限验证（证据见 任务 10.2 REPORT）；10.3 已实现对象 API、multipart/form 真实 MinIO 上传/签名/完成、上传状态/取消、access URL 与 302 redirect，并通过真实 Identity Bearer HTTP 路由、服务重启恢复、MinIO 先完成后的恢复、缺片/错误 ETag/大小不符、重复完成和表单真实 POST policy 验证（证据见 任务 10.3 REPORT）；10.5/10.6 的消息附件引用与 Files/消息/头像/Sticker 回归已完成，10.7 的 MinIO 容器故障/重启、取消、过期清理与访问控制已完成，均见下；完整 OBJ-FAULT-01 其他维度仍未验证，计划覆盖不等于实现。
- 10.4 的实现者验证（证据见 任务 10.4 REPORT）：Files worker 对过期 open 上传会话执行真实 MinIO abort、staging 清理、会话持久化 expired 与文件 deleting，失败保持可重试；真实临时 PostgreSQL + MinIO 验证孤儿对象清理、引用保护与 active 上传保留。真实 Identity 会话登出、真实 Files/MinIO URL TTL 与文件 grant 绑定、真实 Collaboration 消息 grant/成员移除/撤回撤销与 Files access-url/redirect 被验证。跨服务测试使用测试 fixture 直接插入标准 messages/rooms 行，未启动新消息发送/持久化 Worker；消息删除/清除/物理删除/销毁接口、完整 Files 扩展回归与 MinIO 故障矩阵仍未实现，OBJ-ACCESS-02/OBJ-REF-02 中对应动作保持未验证。
- 10.5 的实现者验证（证据见 任务 10.5 REPORT）：`voice`/`video` 接入消息文件内容类型与 Files `message` reserve；真实 Collaboration router、Identity、PostgreSQL、Redis、NATS JetStream、Files server/MinIO 与真实 `collaboration-msgtransfer`/`collaboration-msgpersist`/`collaboration-outbox`/`files-worker` 分阶段验证 image/voice/video/file 各 2 条并发消息。只接受未持久化时 verify 与 file-grants 均为 503，真实 Files worker reconcile 收到 `files_verify_unavailable` 并保留引用；仅启动 msgtransfer 后真实 Redis 读穿可签发 grant 并读取上传字节，PostgreSQL 仍无消息；启动持久化/outbox/Files worker 后 8 条引用由 outbox 确认；先撤回每种类型 1 条释放 4 条引用、另 4 条仍确认，再撤回剩余消息后 8 条引用全部释放。Files 集成 1/1（真实 PostgreSQL/MinIO，owner/purpose 拒绝）、Files unit 30/30、Collaboration unit 54/54，Files 既有 `upload_download_integration` 2/2、`schema_contract` 1/1、`migration_contract` 3/3 回归通过；workspace check、Files/Collaboration scoped fmt/clippy 通过（Collaboration 既有 lib 警告不属于本任务）。该 E2E 使用共享隔离 PG/Files 库并按本次 ID 断言、要求全新 NATS 流，测试默认 ignored，且所有消息使用默认历史/持久选项（未覆盖 online_only/ephemeral 文件消息的专用生命周期）；未覆盖 8.6/8.18 消息删除/物理删除等主动接口或 7.7 保留/销毁清理边界（7.7 已由独立真实用例验证）、完整 Files 扩展/GC/NATS 回归、MinIO 故障/重启/取消/过期矩阵、每端点 20 次/1/5/10 并发/性能/EXPLAIN 或最终独立验收。
- 10.6 的实现者验证（证据见 任务 10.6 REPORT）：新建隔离 PostgreSQL 17.11 回归容器（全新 `syncwave_files`/`syncwave_collaboration` 数据库与角色、Files 3/Collaboration 11 迁移、初始为空）与全新 NATS 卷/空流；Files 全量 `--features integration` 通过 unit 30/30、integration 32/32（覆盖 upload/object upload/object API、Authorization/URL、session cleanup、GC worker 零宽限/孤儿、reference lifecycle/verify 失败保持、NATS 事件/ACL/DLQ、Sticker 收藏、迁移/权限契约、消息附件 reserve），在最终 schema/数据上无回退。当前 Collaboration 回归通过：`files_integration` 当前群头像/房间头像/Files verify 2/2、`object_grant_integration` 1/1、真实 worker 显式 E2E `outbox_files_e2e` 1/1（消息引用/头像/scope）与 `favorites_outbox_e2e` 1/1（Sticker 来源消息→收藏→确认/释放/重加/撤回/scope 保留）、Collaboration unit 54/54。`files_integration`/`stickers_integration` 的旧同步 ACK/`room_seq`/消息立即可见断言不属当前最终契约，未作为通过证据；其显式重写仍是既有后续事项。未新增生产 Rust 代码、迁移或依赖；event E2E 的 Files worker Collaboration/Social verify 配置为未调用占位值，真实 verify 由当前 Collaboration/Files 测试与 10.5 管线覆盖。未执行 10.7 MinIO 故障/重启、20 次/并发/性能/EXPLAIN 或最终独立验收。
- 10.7 的实现者验证（证据见 任务 10.7 REPORT）：新增默认 ignored 的 [minio_fault_restart_integration.rs](../../syncwave-rust/services/files/tests/minio_fault_restart_integration.rs) 与 Cargo target，由宿主机协调器 run-minio-fault-restart.sh 按同步文件真实停止/启动隔离 `syncwave-jw-minio`；使用全新 Files 数据库、真实 PostgreSQL 17.11、NATS 2.11.17、Identity、Files router/Service/S3Client 和生产 `worker::gc_cycle`，无 mock。写入前 MinIO 可用；停机期间 multipart initiate/complete、form complete、owner content、owner DELETE 均返回 503 `dependency_unavailable`，会话/文件保持 `open`/`uploading` 无伪造 ready，过期会话 GC `sessions_expired=0/sessions_deferred=1`；重启后 initiate/complete/form complete/abort/GC/ready 读取成功，complete 与 form 字节一致，真实 MinIO multipart 已清理；9 个未授权/未认证请求全部被拒，`unauthorized_successes=0`。定向复跑真实回归：`object_upload` 7/7、`object_api_http` 1/1、`object_authorization` 2/2、`object_authorization_http` 1/1、`session_cleanup` 2/2、`gc_worker` 4/4、`upload_download` 2/2、Files unit 30/30；workspace check、Files/Collaboration scoped fmt、Files integration tests clippy 通过。测试默认 ignored，必须由协调器串行执行；GC 通过生产 `worker::gc_cycle` 调用而非独立长驻 worker 容器。未执行完整 OBJ-FAULT-01 的 PostgreSQL/worker 崩溃、超时/5xx 系统性注入、每端点 20 次/并发/性能/EXPLAIN 或最终独立验收。
- 10.3 的实现者证据不覆盖每个新端点至少 20 次真实调用、1/5/10 并发档、P50/P95/P99/资源/EXPLAIN 预算和完整 OBJ-* 场景矩阵；这些保持未执行，不能由本轮通过项抵消。10.4/10.5/10.6/10.7 已补充 Files 侧权限/清理/消息附件引用、全量 Files/消息回归子集与 MinIO 容器停机/重启/取消/过期/权限矩阵（见上），但完整 OBJ-FAULT-01 其他维度仍未执行。
- 所有新增/改动的 SQL 必须有真实数据 EXPLAIN/索引/锁/连接证据；上传会话/GC 查询必须在有界批量/索引下工作。对象字节传输按大文件/分片/取消/并发测量，JSON 端点按验收标准的 1/5/10 并发档与 P50/P95/P99 记录；未测项写 blocked，不降低门槛。
- 最终独立验收由未参与实现的 Agent 重跑关键真实子集并给 `passed/failed/blocked`；实现者自测、既有 Files 证据、旧对象/协议证据不能替代 10.1 后续实现的本轮最终结果。通过不自动授权提交、推送、归档、发布或清库/切 live。
