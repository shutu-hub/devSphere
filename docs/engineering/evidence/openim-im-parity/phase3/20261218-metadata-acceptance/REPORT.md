# openim-im-parity Phase 3：消息 metadata 校验、指纹 v2 与 Options 持久化（任务 3.3）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.3。状态：**任务 3.3 完成**。本轮不仅实现真实依赖集成测试，还在本地真实开发栈按受控窗口完成 0008 迁移及 Identity/Collaboration/消息 Worker 的二进制切换。v5 WebSocket metadata 帧、非历史消息的真正处置/在线推送和完整内容类型不在本任务范围。

## 1. 本轮实现范围

- 新增 [message_metadata.rs](../../../../../../syncwave-rust/services/collaboration/src/message_metadata.rs)：严格客户端 metadata 结构、服务端 event metadata、`OfflinePushInfo`、sender platform 归一化、at 数量/重复/字符串/版本校验、v1/v2 请求指纹、版本常量和旧事件默认值。
- 新增 [指纹 v2 契约](../../../../openim-message-fingerprint-v2-contract.md)：v2 二进制布局、v1 旧公式、旧行兼容条件、事件/DB 字段和真实测试边界。
- [消息接受](../../../../../../syncwave-rust/services/collaboration/src/message_accept.rs) 接入 `message.accepted` 的 metadata/Options 校验与重算、`is_online_only` 的 Options 重算、@ 目标和直接会话 @all 检查、`sender_platform`、版本身份兼容及旧 v1 Redis/PG 记录回查；[HTTP 入口](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 支持 metadata、外部发送从 Identity 设备记录取平台、错误码 `invalid_option`/`invalid_mention`，并将请求体上限调整到 512 KiB。
- [内容校验](../../../../../../syncwave-rust/services/collaboration/src/content.rs) 支持 `custom`（保留原始字符串），全局 content 上限从 8,192 字节对齐到 **65,536 字节**；其余声音/视频/@/Markdown/Stream 等类型仍由 8.1/8.2 接入。
- [内部事件](../../../../../../syncwave-rust/services/collaboration/src/message_pipeline.rs) 的 accepted/created 数据增加 `request_fingerprint_version`、`client_flags`、`metadata`，旧事件缺省为 v1/默认 metadata；[to_redis](../../../../../../syncwave-rust/services/collaboration/src/message_transfer.rs) 与 [msgpersist](../../../../../../syncwave-rust/services/collaboration/src/message_persist.rs) 按声明版本重算指纹，msgpersist 将 metadata/Options、sender platform、客户端格式版本和指纹版本写入 `messages` 的 0008 列。
- [幂等记录](../../../../../../syncwave-rust/services/collaboration/src/message_store.rs) 增加带旧缺省值的 v2 指纹版本；新消息始终记 v2，旧 Redis 记录按 v1 规则匹配并在旧 `Claimed/Ready` 情况下保留 v1 发布身份。DB 旧行按 1 兼容，新行写 2。
- [Identity 会话验证](../../../../../../syncwave-rust/services/identity/src/store.rs) 返回设备的 `platform`；[Collaboration 认证模型](../../../../../../syncwave-rust/services/collaboration/src/identity.rs) 带默认值接收该字段。旧内部 Gateway send 请求仍兼容，暂记 `unknown` 平台。
- 更新既有测试中旧 8,192 字节/64 KiB HTTP 体上限断言，并新增 [真实 metadata 集成测试](../../../../../../syncwave-rust/services/collaboration/tests/message_metadata_integration.rs)。

## 2. 验证

环境：WSL `Ubuntu-22.04`、固定 Rust 镜像 digest、真实本地 PostgreSQL 17、Identity、Redis、NATS JetStream、运行中的新 `collaboration-msgtransfer`/`collaboration-msgpersist`、Files/MinIO；请求凭据从本地 env 文件注入，未写入日志。最终验证均在最后一次构建/切换后执行。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --lib --locked` | **51/51** 通过；退出码 0 | [unit-tests.log](logs/unit-tests.log) |
| `cargo test -p syncwave-identity --lib --locked` | **12/12** 通过；退出码 0 | [unit-tests.log](logs/unit-tests.log) |
| `cargo test -p syncwave-collaboration --features integration --test message_metadata_integration --locked -- --test-threads=1` | **4/4** 通过；真实依赖/真实 Workers；退出码 0 | [message-metadata-integration.log](logs/message-metadata-integration.log) |
| `cargo check --workspace --locked` | 通过；退出码 0 | [workspace-check.log](logs/workspace-check.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings -A clippy::too_many_arguments -A clippy::needless_borrows_for_generic_args -A clippy::question_mark -A clippy::never_loop` | 通过；退出码 0（本轮新代码没有新增 lint） | [post-fix-tests-and-clippy.log](logs/post-fix-tests-and-clippy.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings` | **失败**：16 个既有 lib 错误（`too_many_arguments`/`needless_borrows_for_generic_args`/`question_mark`/`never_loop`），与 3.2 既有集合一致；本轮引入的 2 个新 warning 已修复 | [clippy-strict-existing.log](logs/clippy-strict-existing.log) |
| `cargo clippy -p syncwave-identity --lib --locked -- -D warnings` | 通过；退出码 0 | [clippy-identity.log](logs/clippy-identity.log) |
| `cargo clippy -p syncwave-collaboration --features integration --test message_metadata_integration --locked -- -D warnings -A <四个既有 lint>` | 通过；退出码 0 | [clippy-integration-test.log](logs/clippy-integration-test.log) |
| `rustfmt --edition 2021 --check`（两个新 Rust 文件） | 通过；退出码 0 | [rustfmt-new-files.log](logs/rustfmt-new-files.log) |
| OpenSpec 严格校验与 apply 进度 | **通过**（`Change 'openim-im-parity' is valid`）；退出码 0；进度 **12/126**（剩余 114，state=ready）；任务 3.3 已勾选 | [openspec-validate.log](logs/openspec-validate.log)、[instructions JSON](logs/openspec-instructions-apply.json) |
| Markdown 相对链接检查 | **259/259** 条相对链接存在，16 个文档；退出码 0 | [links-check.log](logs/links-check.log) |

集成测试覆盖的实际行为：

- 文本带 at/attached/ex/offline push/format 的 metadata：目标、Options（与 11 键普通默认一致）、`sender_platform=test`（从真实 Identity 设备登录派生）、`request_fingerprint_version=2` 确实写入真实 `messages`；同键同请求返回同一 ACK，改变 `attached_info` 返回 `message_conflict` 且只保留一条消息。
- `custom` 内容与真实 Files 上传的 `image` 内容接受并经真实 Workers 持久化，metadata/Options 一致。
- `stream + is_online_only` 返回 `invalid_option`；非成员 @ 返回 `invalid_mention`；直接会话 `at_all` 返回 `invalid_mention`；metadata 中伪造 `options` 返回 `invalid_request`；这些失败请求不改变房间 `last_seq` 或消息计数。
- 直接插入的 v1 旧行（`request_fingerprint_version=1`、旧 `request_hash`）在同内容+旧默认 metadata 重试时返回原 `message_id`；带新语义 metadata 的同键请求返回 `message_conflict`。旧行兼容由版本+旧公式+metadata 默认性共同判定。
- 内部 Gateway 的旧扁平发送请求（无 metadata）仍被接受并持久化，`sender_platform` 当前为 `unknown`，证明现有 Gateway 调用路径未被新字段破坏。

## 3. 备份、迁移与本地运行时切换

- 迁移前新备份：WSL `/root/syncwave-backups/20261218-collaboration-0008-pre/syncwave_collaboration.dump`，权限 700，`pg_dump -Fc` 退出码 0，大小 **20,680,427** 字节，SHA-256 `4ab9196d2310c1f6fa729584a515aed007a059d8ca292132f4515cda51b02d3e`；备份前迁移版本 `1..7`、业务表关键计数 `9007|68099|80129|86341|206436`、列数 104。见 [backup-and-restore.log](logs/backup-and-restore.log) 和 [backup-manifest.txt](logs/backup-manifest.txt)。
- 将备份恢复至临时库：`createdb`/`docker cp`/`pg_restore --no-owner --no-privileges` 退出码均 0；临时库迁移版本 `1..7`、关键计数与列数（104）与源一致；随后删除临时库。Phase 0 的全量 PostgreSQL/Redis/NATS/MinIO 备份仍在，见 [Phase 0 基线](../../phase0/20261217/BASELINE-BACKUP.md)。
- 使用固定 Rust 镜像中的 `/target/debug/collaboration-migrate` 应用 0008：退出码 0；迁移版本变为 `1..8`；关键计数不变；列数 104→137；三张新表存在；旧消息 80,129 行全部为 `request_fingerprint_version=1`、`options='{}'`。见 [migration-apply.log](logs/migration-apply.log)。该日志中首次新表计数 SQL 因 shell 展开 `$$` 失败，随后改用 psql stdin 的 heredoc SQL 重跑并验证三张表存在；迁移命令本身退出码为 0。
- 运行时切换：Identity 重启后 `health/ready`=200，注册/登录/`users/me` 均 200（[identity-rollout.log](logs/identity-rollout.log)）；最终构建后依次重启 `collaboration-msgpersist`、`collaboration-msgtransfer`、`collaboration-app`，三者 running，Collaboration `health/ready`=200（[worker-and-app-rollout.log](logs/worker-and-app-rollout.log)）。最终构建退出码 0（[rollout-build.log](logs/rollout-build.log)）。最终集成测试在切换后的运行栈上通过。
- 这是本地开发栈的受控演进，不是生产部署；未提交、未推送、未归档。备份/恢复验证证明 0008 前数据可恢复；0008 是 forward-only 迁移，不执行降级迁移。

## 4. 未完成/限制

- **非历史处置仍未实现**：本任务只完成接受/指纹/Options 持久化；`is_online_only` 等产生非历史 Options 的消息仍需任务 3.4（to_redis 分类、不分配序号/不写缓存/不发布 toPersist）和任务 3.5（在线 ephemeral/Push）接管。当前运行栈不会由现有 v4 客户端提交 metadata；新 HTTP metadata 入口接受有效 `is_online_only` 后，其最终处置尚未完成，不能把本任务当作处置/推送验收。
- **v5 帧未接线**：Gateway 仍需任务 2.3 解析/转发 `metadata` 与客户端 flags；内部 Gateway 发送目前固定 `sender_platform=unknown`，真实设备平台派生待 2.3/相关设备任务。
- **内容类型与大小边界**：当前只接受 text/image/file/sticker/custom；声音/视频/@/Markdown/Stream/业务通知等由 8.1/8.2 接入。NATS message streams 的 `max_message_size` 仍为 256 KiB；64 KiB content 加最大 metadata 的 JSON 逃逸在极端控制字符场景可能超过该值（Publish 会拒绝，不会假成功），需任务 3.4/3.9 或对应基础设施任务处理并做真实测试。
- **事件版本切换**：内部事件信封 `schema_version` 仍是 1，新增字段是向后可解码增量；正式事件双版本/排空切换仍属任务 3.4/3.7。旧 v1 事件缺省解码有单元测试，但本轮没有真实旧事件队列的回放验证。
- **历史读取**：metadata/Options 已写入 `messages`，但 HTTP history/read 与 v5 消息帧的 metadata 回传仍属后续任务；搜索任务/流式终态表也尚未由 msgpersist 写入（3.6/8.8/8.11+）。
- 既有 `room_message_integration`/`files_integration` 等旧集成用例仍包含同步 ACK/`room_seq` 期望，与当前异步主链不符；本轮只更新了它们的 64 KiB/512 KiB 输入边界并运行了新的异步 metadata 集成测试，未把这些旧套件作为通过证据，需任务 3.8/3.9 统一更新。
- `cargo fmt -p syncwave-collaboration -- --check` 的既有未修改文件格式差异未在本轮清理；新建文件直接 rustfmt 检查通过。严格 clippy 的 16 个既有错误同样未清理。

## 5. 结论

任务 3.3 的接受校验、v1→v2 请求指纹兼容、11 键 Options 重算与消息 metadata/Options 持久化已接入真实消息主链，并通过真实 Identity/PostgreSQL/Redis/NATS/Files 的文本、媒体、自定义、冲突、非法选项、非法 @、旧消息幂等测试；0008 已在受控备份/恢复验证后应用到当前本地开发库并完成相关服务切换。非历史消息处置/在线推送、v5 Gateway 帧、完整内容类型和正式事件格式切换仍是后续任务，当前不构成完整 v5 或最终独立验收声明。

本轮源码、测试、契约、文档、原始日志和备份/迁移证据的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
