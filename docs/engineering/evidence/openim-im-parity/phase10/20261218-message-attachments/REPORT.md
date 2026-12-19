# openim-im-parity Phase 10：消息图片/语音/视频/文件附件与 Files 引用生命周期（任务 10.5）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.5。状态：**任务 10.5 已实现并通过真实 Identity/PostgreSQL/Redis/NATS/Files/MinIO 与真实消息/Files worker 分阶段验证**；8.2 的其余内容类型/媒体校验、8.6/8.18/7.7 的消息删除/清除/物理删除/销毁以及 10.6/10.7 的完整 Files 回归与 MinIO 故障矩阵**没有在本轮伪造为已验证**。未提交/推送/归档/部署；未重启或切换 live。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[Collaboration 服务说明](../../../../../../syncwave-rust/services/collaboration/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- **消息类型**：[content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs) 将 `voice`、`video` 纳入 `is_file_content_type`，并让 `validate_message_content` 接受二者；内容仍只接受规范紧凑单键 JSON `{"file_id":"<正十进制雪花>"}`。`message_accept` 继续在 ACK 前调用真实 Files `message` reserve；`message_transfer`/`message_persist`/撤回与 `file_refs` 的读穿、verify、`/v1/file-grants`、`file.reference.confirmed`/`released` 继续复用既有主链，没有新增接口、迁移、依赖或第二数据源。`content.rs` 单元测试的文件类型列表已覆盖 `voice`/`video`。
- **Files 预留**：[service.rs](../../../../../../syncwave-rust/services/files/src/service.rs) 的 Collaboration `message` reserve 接受 `voice`/`video`；`validate_file_for_reserve` 将二者映射为 `purpose=message`、owner 必填、无需安全位图（`image` 仍需安全位图；`voice`/`video`/`file` 只要求 ready+owner+purpose）。语音/视频字节目前由既有通用消息文件路径保存（通常为 `application/octet-stream`），**不新增**音频/视频 MIME、时长、转码或媒体安全校验。新增单元 `message_attachment_reserve_shapes_include_voice_and_video` 与真实 PostgreSQL/MinIO 集成测试 [message_attachment_reservation_integration.rs](../../../../../../syncwave-rust/services/files/tests/message_attachment_reservation_integration.rs)（image/voice/video/file reserve、voice/video 非 owner 和错误 purpose 拒绝、引用行为未确认）。
- **真实主链 E2E**：新增 [file_attachment_pipeline_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/file_attachment_pipeline_integration.rs)（`integration` feature、显式 `--ignored`）。测试启动真实 Collaboration HTTP router、真实 Identity 注册/登录、真实 Files server/MinIO、真实 PostgreSQL/Redis/NATS，并在同一进程空间顺序启动当前工作树的真实 `collaboration-msgtransfer`、`collaboration-msgpersist`、`collaboration-outbox` 和 `files-worker`；不启动或模拟任何替身。其真实阶段为：
  1. **接受未持久化**：并发发送 image/voice/video/file 各 2 条（共 8 条）。每条 Files message 引用均存在且 `confirmed_at IS NULL`；`/internal/v1/file-references/verify` 与 `/v1/file-grants` 返回 503 `message_state_unavailable`；PostgreSQL 无对应消息。
  2. **预持久化保护**：以 1s reconcile horizon 启动真实 `files-worker`。worker 调用真实 Collaboration verify 并记录 `files_verify_unavailable`；捕获日志 `pending=13`（本次 8 条 + 隔离共享库既有 5 条未确认引用）。等待后 8 条引用仍全部未确认、PostgreSQL 仍无消息。`files_worker_pre_persist_verify_log` 原样保存在 [E2E 日志](logs/cargo-file-attachment-pipeline.log)。
  3. **主链读穿**：只启动真实 `collaboration-msgtransfer`。verify 变为 200 且 8 项全部 active；成员经真实 `/v1/file-grants` 取得短时 grant，经真实 Files `/v1/files/{file_id}/content` 读取到与上传字节一致的内容；PostgreSQL 仍无对应消息，Files 引用仍未确认（真实 worker 已停）。
  4. **outbox 确认与逐消息释放**：启动真实 `collaboration-msgpersist`、`collaboration-outbox`、第二个 `files-worker`（长 reconcile horizon，确保确认只走真实 outbox 事件）。消息落库、outbox 发布 8 个 `file.reference.confirmed`、Files 8 条引用确认。先并发撤回每种类型各 1 条，4 条引用被释放且另 4 条仍确认；再并发撤回剩余 4 条，8 个 `file.reference.released` 发布且引用清空；所有消息进入撤回态、正文清空，已撤回消息不再签发新 grant。
- **并发与无 mock**：上述 8 次接受并发、每轮 4 次撤回并发；所有依赖为真实进程/容器/数据库/对象存储，worker 二进制来自当前 workspace，失败不映射为成功。测试不包含 mock、内存替身或固定成功路径。

## 2. 环境

- 隔离网络 `syncwave-jw-isolated`；真实 PostgreSQL 17.11（`syncwave-jw-postgres`）、MinIO `RELEASE.2025-07-23T15-54-02Z`、Redis 7.4.11 ACL、真实 `identity-server`，NATS 2.11.17 JetStream 项目 ACL（`syncwave-jw-object-nats`，**专用全新卷** `syncwave-jw-message-attachments-nats-data`）；当前工作树 `files-server`（sha256 `49dc15c54abbd6cac990a2fb8fd9a2a8244df77845df3f390cc3c2871697dee1`）与真实 Collaboration router。完整事实见 [environment.log](logs/environment.log)、[environment-raw.log](logs/environment-raw.log)、[environment-containers.log](logs/environment-containers.log)。
- NATS 启动后由 `nats_p1_setup` 从空流重建全部项目流与消费组（16 shard × seq/push/persist = 48 个 message consumers、Files durable consumer 等）；输出见 [start-isolated-attachment-stack.log](logs/start-isolated-attachment-stack.log)。测试前 `nats-setup` 流为空。
- 复用任务 10.2-10.4 的隔离 PostgreSQL/MinIO/Redis/Identity；本轮重建隔离 Files server 与专用 NATS 卷/容器。隔离库既有测试行保留；E2E 只按本次消息 ID 过滤断言。既有 pending outbox 在开发过程的一次非证据运行中被真实 outbox worker 排空；最终捕获运行开始前查询为 0，运行后仍为 0。
- 跨服务 E2E 使用 `.env` + `p1-tests.local.env` + `collaboration.local.env` + `collaboration.migrate.local.env` + `files.tests.local.env`，覆盖 Identity 内部 URL、Collaboration service token、Files server URL，并生成隔离测试所需的随机 social caller token。Files worker 启动需要的 `SYNCWAVE_SOCIAL_INTERNAL_URL`/`SYNCWAVE_SOCIAL_SERVICE_TOKEN` 在测试中指向真实 Identity URL 与随机 token；测试不创建任何 Social 引用、不调用 Social API，因此不构成 Social E2E。见 [run-cargo-collaboration-attachments.sh](scripts/run-cargo-collaboration-attachments.sh)。
- live `syncwave-s1-*` 保持 `Exited (255)`；并行 `social-it-*`/`syncwave-social-it-*` 栈未被本任务触碰。验证后 6 个隔离任务容器均已停止（`Exited (0)`）。未清库、未删除旧隔离数据卷、未修改 live 数据。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| Files unit | **30 passed / 0 failed**（含 `message_attachment_reserve_shapes_include_voice_and_video`） | [cargo-unit-files.log](logs/cargo-unit-files.log) |
| Collaboration unit | **54 passed / 0 failed**（含文件类型校验） | [cargo-unit-collaboration.log](logs/cargo-unit-collaboration.log) |
| Files `message_attachment_reservation_integration`（真实 PostgreSQL/MinIO） | **1 passed / 0 failed**：image/voice/video/file reserve；voice/video 非 owner、错误的 sticker purpose 拒绝；4 条引用均未确认 | [cargo-message-attachment-reservation.log](logs/cargo-message-attachment-reservation.log) |
| Collaboration `file_attachment_pipeline_integration`（真实 Identity/PG/Redis/NATS/Files/MinIO + 4 个真实 worker；ignored 显式运行） | **1 passed / 0 failed**：8 条并发接受；预持久化 verify/file-grants 503；真实 Files worker verify 失败并保留引用；Redis 读穿 grant 与真实字节；持久化/outbox 确认；两轮并发撤回、逐消息释放、8 条引用清空 | [cargo-file-attachment-pipeline.log](logs/cargo-file-attachment-pipeline.log) |
| 既有 Files 回归 | `migration_contract` **3/3**、`schema_contract` **1/1**、`upload_download_integration` **2/2**，均 exit 0 | [cargo-files-regression.log](logs/cargo-files-regression.log) |
| 静态检查 | `cargo check --workspace --locked` exit 0；Files/Collaboration scoped `fmt --check` exit 0；Files clippy exit 0 无警告；Collaboration 新测试目标 clippy exit 0（该 crate 既有 lib 警告与本任务无关，新测试无警告） | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-files.log](logs/cargo-clippy-files.log)、[cargo-clippy-collaboration-attachments.log](logs/cargo-clippy-collaboration-attachments.log) |
| 构建 | `cargo build --workspace --bins --locked` 与 `nats_p1_setup` example 均 exit 0；当前 Files server/worker 与 message worker 二进制来自该工作树 | [cargo-build-workspace-bins.log](logs/cargo-build-workspace-bins.log)、[cargo-build-nats-setup.log](logs/cargo-build-nats-setup.log) |
| OpenSpec | strict validate 两个 change 均有效；apply 进度见 [openspec-progress.log](logs/openspec-progress.log)（10.5 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| 证据一致性检查 | 见 [message-attachments-evidence-check.log](logs/message-attachments-evidence-check.log) 与 [check-message-attachments-evidence.js](logs/check-message-attachments-evidence.js) | 同左 |
| 秘密扫描 | 见 [secret-scan.log](logs/secret-scan.log)（仅记录 secret/env/evidence 文件计数和命中数，不输出值） | 同左 |
| Markdown 相对链接 | [links-check.log](logs/links-check.log) | 同左 |
| 工作树与证据清单 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 同左 |

E2E 证据运行的关键输出（原始日志可见）：

```text
file_attachment_uploaded_kinds=image,voice,video,file
files_worker_pre_persist_verify_log={"...","fields":{"code":"files_verify_unavailable","family":"standard","pending":13},...}
read_through_grants_and_content=true
persisted_confirmations=true
recall_releases_and_other_references=true
message_attachment_pipeline_real=true
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

`file_attachment_pipeline_integration` 由测试进程把四个真实 worker 的日志重定向到临时目录；该临时目录属于一次性的 cargo 容器，不随证据保留。测试断言和 Files worker 的 `files_verify_unavailable` 日志行已包含在上面的捕获输出中。日志由 [capture.js](logs/capture.js) 保存 stdout/stderr 与退出码，不包含凭据值或完整签名 URL。

## 4. 限制与未完成

- **内容类型与媒体边界**：本轮仅让 `voice`/`video` 成为当前文件类消息 token 并接入规范 `file_id` 附件与 Files reserve；没有实现 8.2 的其余消息类型、voice/video 专属元数据/MIME/时长/转码/媒体安全校验或 8.11-8.14 搜索/流式/全类型。Voice/video 文件按通用消息文件保存，不宣称音频/视频内容格式验收。
- **临时/仅在线文件消息**：E2E 的 8 条消息均使用默认历史/持久选项，没有设置 online_only/ephemeral；被 Options 分类为临时/仅在线的文件消息的完整 Files 预留→确认/释放生命周期不在本轮已验证范围，仍由 8.2/8.3 等后续任务及其规格边界承接（既有 `im-openim-message-pipeline` 规格也明确该临时文件生命周期不属于旧 change 已完成范围）。
- **删除/清除/物理删除/销毁**：8.6/8.18/7.7 对应消息业务接口尚未实现；本轮只验证了撤回产生的 `file.reference.released`、逐消息引用隔离和 Files worker 清空引用，没有伪造删除/清除/销毁后的对象拒绝。
- **E2E 隔离边界**：测试使用共享隔离 PostgreSQL/Files 库，按本次生成的 message/file ID 断言；数据库中存在并保留其它测试行（录制时 Files 引用未确认 5 条，真实 worker 第一次 reconcile 的 `pending=13` 即本任务 8 条 + 这 5 条）。NATS 重建为空流，因此不能在同一 NATS 上并发或连续重跑该 ignored E2E；测试默认不运行。隔离库既有 pending outbox 已在开发过程的非证据运行中排空，最终捕获运行的开始/结束 pending 均为 0。E2E 使用随机 social caller token/真实 Identity URL 作为 Files worker 的 social 配置占位，不涉及 Social 数据或请求。
- **并发与性能**：并发是功能并发（8 条同时发送、两轮各 4 条同时撤回），不是验收计划要求的每端点 20 次正式调用、1/5/10 并发档、P50/P95/P99、资源/SQL EXPLAIN 预算或 64 KiB/大对象吞吐测试；没有执行。
- **未执行**：完整 Files integration/NATS/GC worker/reference lifecycle 套件、独立的 Files worker 重启/故障注入、MinIO 故障/重启/取消/过期矩阵、客户端媒体 UI、最终独立验收。它们仍分别由 10.6、10.7、8.2/11.x 与后续独立验收承接，不能由本轮通过项抵消。
- **无迁移/新依赖**：本轮未新增数据库迁移或生产依赖；voice/video 类型只复用既有 Files `message` purpose 与引用 schema。现有 Files reserve 单元和既有 Files 回归通过，但不替代任务 10.6 的完整 Files 回归。

## 5. 主要文件

- [content.rs](../../../../../../syncwave-rust/services/collaboration/src/content.rs)、[service.rs](../../../../../../syncwave-rust/services/files/src/service.rs)
- [file_attachment_pipeline_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/file_attachment_pipeline_integration.rs)、[message_attachment_reservation_integration.rs](../../../../../../syncwave-rust/services/files/tests/message_attachment_reservation_integration.rs)
- [对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[Files README](../../../../../../syncwave-rust/services/files/README.md)、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本、原始日志、环境和检查器见本目录 `scripts/`、`logs/`。
