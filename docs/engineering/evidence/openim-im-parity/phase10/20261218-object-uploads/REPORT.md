# openim-im-parity Phase 10：Files 对象上传 API 与真实 MinIO/Identity 验证（任务 10.3）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.3。状态：**10.3 对象 API 已实现并通过真实 PostgreSQL/MinIO/Redis/Identity 验证；10.4-10.7 的权限清理、消息附件引用、既有 Files 全量回归和 MinIO 故障/取消/过期验收未实现**。未改 0001-0003，未使用 mock；未提交/推送/归档/部署；未重启或切换 live。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 新增 [s3.rs](../../../../../../syncwave-rust/services/files/src/s3.rs)：真实 MinIO 的 SigV4 预签名与控制面客户端。实现 multipart upload 初始化/ListParts/Complete/Abort、按 part 的短时 PUT URL、受限 POST form policy（`$bucket`/`$key`/精确 `content-length-range`/签名/短 TTL）、原图/缩略图短时 GET URL；对象 key 由 Files 的 `staging/original/thumbnail + file_id` 派生，响应不返回 MinIO upload ID 原始值、对象 key、bucket 或凭据，不打印签名 URL。修复了 MinIO 返回 `&#34;` 数字实体 ETag 时的 XML 解码。
- [service.rs](../../../../../../syncwave-rust/services/files/src/service.rs)、[store.rs](../../../../../../syncwave-rust/services/files/src/store.rs)、[error.rs](../../../../../../syncwave-rust/services/files/src/error.rs)、[http.rs](../../../../../../syncwave-rust/services/files/src/http.rs) 实现并接入：
  - `GET /v1/object/part-limit`、`POST /v1/object/part-size`（25MiB 上限、5MiB 最小分片、message/moment 最多 5 片、sticker/room_avatar 1 片；未知 purpose/字段/查询参数拒绝）。
  - `POST /v1/object/multipart/initiate`、`/sign`、`/complete`、`GET/DELETE /v1/object/uploads/{upload_id}`；真实 MinIO ListParts 校验分片数量/大小/ETag，再真实 Complete 并核对 staging 对象大小。
  - `POST /v1/object/form/initiate`、`/complete`；真实 MinIO POST policy 的精确 key/大小由 MinIO 强制执行，complete 再验证真实对象存在、大小和内容规则。
  - `POST /v1/object/access-url` 与 `GET /v1/object/redirect/{file_id}`；复用当前 Files read 授权（owner 未绑定或短时 grant，均支持可选 `X-Syncwave-File-Grant` 头），只对 ready 文件，thumbnail 仅在安全位图且有缩略图时签发，GET URL/redirect TTL ≤30s，redirect 为 302 + `Cache-Control: no-store`，拒绝时不返回 Location。
- 幂等：按 `SHA-256("syncwave-files-upload-request-v1" + length-prefixed(mode,purpose,normalized name,decimal size,content_type))` 保存 `request_fingerprint`；同 owner/key 同 payload 复用同一 file/upload，不创建第二个对象/会话；payload/mode 冲突返回 `upload_idempotency_conflict`；multipart 重试返回当前状态（open/completed/aborted/failed，过期返回 `upload_expired`），form open 重试返回同一会话和新的短时 fields，终态 form 返回 `upload_state_conflict`。没有新增客户端可控字段或第二事实源。
- 完成/恢复：文件 ready 与会话 completed 在同一 PostgreSQL 事务中提交；真实字节嗅探、图片尺寸/安全位图、缩略图与 moment 重编码复用单请求上传的同一 `images::inspect` 逻辑；staging 在 DB 提交后清理。MinIO 已 complete 而 Files 尚未 finalize（进程中断/并发窗口）时，重试从精确大小的 staging 对象恢复；并发/已完成重试从 PostgreSQL 会话状态返回同一 FileView。
- 状态/取消：过期 open 会话由 API 以 effective `expired` 对外返回并拒绝新签名/完成/重试；DELETE 对 open/expired 执行真实 AbortMultipartUpload 与 staging 清理，aborted/expired 重复 DELETE 幂等；completed/failed 返回 `upload_state_conflict`；GET 仅 owner。持久化 expired、过期会话 GC 与清理重试留给 10.4/10.7。
- 测试：新增 [object_upload_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_upload_integration.rs)（真实 PG/MinIO 的 7 个用例）与 [object_api_http_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_api_http_integration.rs)（真实 Identity Bearer + Files 真实 HTTP 路由 + 真实 PG/MinIO 的 HTTP E2E）。契约与验收计划补充了 10.3 状态、form `expires_at` 语义、access-url grant 头、请求指纹、重试/过期/取消和恢复语义。

## 2. 环境

- 隔离栈 `syncwave-jw-isolated`：真实 PostgreSQL 17.11（`syncwave-jw-postgres`，`syncwave_files` 迁移 1,2,3）、真实 MinIO RELEASE.2025-07-23T15-54-02Z（`syncwave-jw-minio`，bucket `syncwave-files` 与 `syncwave-files-test`，私有、最小权限服务用户）、真实 Redis 7.4.11 ACL（`syncwave-jw-object-redis`）、真实 `identity-server`（`syncwave-jw-object-identity`，连接真实 PostgreSQL/Redis）；测试使用 `files.tests.local.env` 的测试 bucket/凭据。HTTP 用例在测试进程内绑定真实 Files router，使用 Identity 公共 `register/login` 获得的真实 Bearer token 调用全部对象端点。
- Identity 容器启动时发现 `identity.local.env` 缺少 Identity 当前必填的 `SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN`；本轮为隔离容器生成一个随机、独立的 caller token（未改项目 env 文件、未改源码，Files/HTTP 测试不经过 Social 服务）。证据见 [environment.log](logs/environment.log)。
- live `syncwave-s1-*` 容器保持 `Exited (255)`；并行运行的 `social-it-*`/`syncwave-social-it-*` 栈未停止/重启。测试后隔离栈的 PostgreSQL/MinIO/Redis/Identity 均已停止（`isolated_stack_stopped_after_verification=yes`）；未清库、未停其他项目容器。启动/停止脚本见 [scripts/start-isolated-object-stack.sh](scripts/start-isolated-object-stack.sh)、[scripts/stop-isolated-object-stack.sh](scripts/stop-isolated-object-stack.sh)。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| Files unit（含 S3 规则、分片计划、指纹、redirect） | **29 passed / 0 failed** | [cargo-unit-files.log](logs/cargo-unit-files.log) |
| `object_upload_integration`（真实 PostgreSQL+MinIO） | **7 passed / 0 failed**：part-limit/part-size、multipart 图片请求、服务实例重启、MinIO 先完成后的恢复、缺片/错 ETag/大小错、重复 complete、真实 form POST policy/错大小、access URL/grant、取消/过期 | [cargo-object-upload.log](logs/cargo-object-upload.log) |
| `object_api_http_integration`（真实 Identity Bearer + HTTP 路由 + PostgreSQL/MinIO） | **1 passed / 0 failed**：真实注册/登录、全部对象路由、真实分片 PUT、form POST、access-url/redirect、grant 头、跨用户/未知字段/过期/取消/重启 | [cargo-object-http.log](logs/cargo-object-http.log) |
| 既有 Files 回归 | `upload_download_integration` **2/2**、`schema_contract` **1/1**、`migration_contract` **3/3** | [cargo-files-regression.log](logs/cargo-files-regression.log) |
| 静态检查 | `cargo check --workspace --locked`、Files scoped `cargo fmt -- --check`、`cargo clippy -p syncwave-files --features integration --tests --locked` 均 exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy.log](logs/cargo-clippy.log) |
| 证据一致性检查 | **13/13** | [object-upload-evidence-check.log](logs/object-upload-evidence-check.log)、[check-object-upload-evidence.js](logs/check-object-upload-evidence.js) |
| OpenSpec | 两个 change strict valid；进度 **59/126**（remaining 67，task_id=94 done=true，10.3 已勾选，10.4-10.7 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Markdown 相对链接 | 见 [links-check.log](logs/links-check.log) | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

实际执行命令由 [scripts/run-cargo.sh](scripts/run-cargo.sh)（真实 PG/MinIO 测试）与 [scripts/run-cargo-http.sh](scripts/run-cargo-http.sh)（额外把 Identity 指向隔离 `identity:17001`）记录到日志头部；所有日志由 logs/capture.js 保存 stdout/stderr 与 exit code，不包含凭据值或完整签名 URL。

## 4. 限制与未完成

- **10.4-10.7 未实现**：访问撤销/成员移除/撤回删除后的拒绝、URL/grant 过期负向矩阵、过期会话 GC/孤儿清理、消息/语音/视频附件引用绑定、既有 Files 全量回归、MinIO 停机/重启/取消/超时/过期验收仍未实现；本轮不代表对象能力整体验收通过。
- **未执行的测试**：每个新端点至少 20 次真实调用、1/5/10 并发档、P50/P95/P99/资源/SQL EXPLAIN 预算、完整 OBJ-* 场景矩阵、完整 `syncwave-files --features integration` 套件与独立验收均未完成。`gc_worker_integration` 在共享隔离库上尝试时受既有大量无关 eligible 行和 0ms grace 全局批量断言影响（4 个用例仅 1 个通过），`reference_lifecycle_integration` 的 worker 用例因测试 env 未提供 NATS 配置而在 `WorkerConfig` 加载失败；两者均未作为 10.3 通过证据，结果记录见 [not-used-existing-suite-attempts.log](logs/not-used-existing-suite-attempts.log)。
- **已实现实现者自测而非最终独立验收**：HTTP 用例使用测试进程内的真实 Files router，不是打包 Electron/Web UI 端到端；Identity 测试用户/会话保留在隔离 Identity DB 中（未调用删除用户 API）；并发 initiate/complete 的完整竞争矩阵未验证，重复 multipart 初始化在竞争失败时通过尽力 abort 未提交的 MinIO upload。过期会话的数据库状态持久化、GC 清理和 fault/retry 证据由 10.4/10.7 承接。
- 工作区有并行会话的未提交改动；本证据只绑定本轮 Files 源码、测试与文档范围。测试用隔离 PG 是既有测试库（含 10.2 与旧任务行），未用于 live；未提交、推送、归档或部署。

## 5. 主要文件

- [s3.rs](../../../../../../syncwave-rust/services/files/src/s3.rs)、[service.rs](../../../../../../syncwave-rust/services/files/src/service.rs)、[store.rs](../../../../../../syncwave-rust/services/files/src/store.rs)、[http.rs](../../../../../../syncwave-rust/services/files/src/http.rs)、[error.rs](../../../../../../syncwave-rust/services/files/src/error.rs)
- [object_upload_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_upload_integration.rs)、[object_api_http_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_api_http_integration.rs)
- [对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[Files README](../../../../../../syncwave-rust/services/files/README.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本、原始日志与检查器见本目录 `scripts/`、`logs/`。
