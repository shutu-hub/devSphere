# openim-im-parity Phase 10：Files 对象访问授权、会话撤销与过期/孤儿清理（任务 10.4）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.4。状态：**Files 侧任务 10.4 已实现并通过真实 PostgreSQL/MinIO/Redis/Identity/NATS/Collaboration/Files 验证**；消息用户删除/清除/物理删除/销毁接口仍属未实现的 8.6/8.18/7.7 等任务，相关拒绝场景**没有在本轮伪造为已验证**。未提交/推送/归档/部署；未重启或切换 live。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- **过期上传会话清理**：[store.rs](../../../../../../syncwave-rust/services/files/src/store.rs) 增加过期 open 会话批量选择、`FOR UPDATE SKIP LOCKED` 单会话重新锁定和原子 expired/deleting 转换；[worker.rs](../../../../../../syncwave-rust/services/files/src/worker.rs) 在 `gc_cycle` 文件 GC 前执行：
  - 按既有 `(state, expires_at, upload_id)` 索引选择 `expires_at <= now()` 的 open 会话，遵守 `gc_batch`；
  - 对每个会话以短事务重新核对，真实调用 MinIO `AbortMultipartUpload`（`NoSuchUpload` 视为已清理；表单无 multipart）并删除 `staging/{file_id}`；
  - 成功后同一事务将会话持久化 `expired`、把 uploading 文件置为 `deleting`，由既有文件 GC 清理对象和行；任何 MinIO/数据库失败回滚并保留 open/uploading，下一周期重试；
  - `GcReport` 增加 `sessions_expired`/`sessions_deferred` 并写入维护日志。未过期会话、正在上传分片、其他用户对象、有效引用文件均不受影响。
- **访问授权/URL 有效期**：沿用 10.3 的 Identity `sessions/verify`、owner-unbound、ready 与短时 grant 授权。新增测试覆盖真实 Identity 登出后新对象请求 401、已签发短 URL 只在自身 TTL 内可用、真实 MinIO 2 秒预签名 URL 过期 403、绑定文件 owner/非 owner 都需 grant、过期/错误用户/错误 purpose grant 拒绝、引用释放后仍拒绝无 grant 访问。未新增第二授权来源或 mock。
- **消息/成员移除下的授权**：新增真实 Collaboration 测试，使用真实 Identity、Files 服务/HTTP、MinIO、PostgreSQL、Redis 与 NATS：
  - 对真实持久化消息签发真实 `/v1/file-grants`，当前成员经真实 Files `/v1/object/access-url` 与 `/redirect` 读取真实对象；无 grant 的 Files access-url/redirect 返回 404 且 redirect 无 `Location`。
  - 成员移除后 file-grants 不再签发、Files 拒绝无 grant 的新请求；成员移除不产生 `file.reference.released`。
  - 撤回后对所有剩余成员停发 grant，并产生 `file.reference.released` outbox；Files 无 grant 请求继续拒绝。
- **孤儿对象与引用保护**：沿用既有 orphan_sweep/文件 GC；新增临时真实 PostgreSQL（完整 3 个迁移）+ 真实 MinIO 测试，覆盖 staging/original/thumbnail 孤儿清理、unmanaged 前缀保留、有效 `file_references` 的 ready 对象保留、重复 GC 安全，以及真实 MinIO `NoSuchBucket` abort 失败后保持 open/uploading、后续重试成功。
- **测试**：新增 Files [session_cleanup_integration.rs](../../../../../../syncwave-rust/services/files/tests/session_cleanup_integration.rs)、[object_authorization_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_authorization_integration.rs)、[object_authorization_http_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_authorization_http_integration.rs) 与 Collaboration [object_grant_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/object_grant_integration.rs)；Cargo 注册对应 integration tests。无新增迁移、无新生产依赖。

## 2. 环境

- 隔离网络 `syncwave-jw-isolated`；真实 PostgreSQL 17.11（`syncwave-jw-postgres`）、MinIO `RELEASE.2025-07-23T15-54-02Z`（`syncwave-jw-minio`）、Redis 7.4.11 ACL（`syncwave-jw-object-redis`）、真实 `identity-server`（`syncwave-jw-object-identity`）、真实 NATS 2.11.17 JetStream 项目 ACL 配置（`syncwave-jw-object-nats`，复用隔离测试数据卷，启动时恢复既有测试流/消费者）、当前工作树的 `files-server`（`syncwave-jw-object-files`，sha256 `318534921f5ed7b8a38da25d7a91a6ba89dc86fddb52a7fe6cde345f5b16fa75`）和真实 Collaboration router。完整事实见 [environment.log](logs/environment.log)。
- Files 旧测试复用任务 10.2/10.3 的隔离 PostgreSQL/MinIO/Redis/Identity；本轮只创建/启动了隔离 Files server 与 NATS。NATS 使用既有隔离 `syncwave-jw-nats-data` 测试卷，不涉及 live。NATS/Redis 中存在测试期间写入的数据。
- 运行脚本：[run-cargo-files-auth.sh](scripts/run-cargo-files-auth.sh)（真实 Files 测试与 NATS/Identity 测试 env）、[run-cargo-collaboration-grant.sh](scripts/run-cargo-collaboration-grant.sh)（真实 Collaboration 测试）、[start-isolated-object-auth-stack.sh](scripts/start-isolated-object-auth-stack.sh)、[stop-isolated-object-auth-stack.sh](scripts/stop-isolated-object-auth-stack.sh)。所有秘密只从忽略的本地 env 注入，不写入证据。
- 本地 env 漂移处理：隔离 Identity 缺少 social caller token 时生成随机值启动（10.3 已记录）；Collaboration 本地 env 缺少 `SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN`，本轮为真实 router 注入随机独立 token；未修改项目 env 文件或源码。跨服务测试使用 `.env`/`p1-tests.local.env`/`collaboration*.env`/`files.tests.local.env`，并覆盖 Identity 内部 URL、Collaboration service token、Files server URL。见 [not-used-initial-grant-fixture-failure.log](logs/not-used-initial-grant-fixture-failure.log) 及相关说明。
- live `syncwave-s1-*` 保持 `Exited (255)`；并发 `social-it-*`/`syncwave-social-it-*` 栈保持运行且未触碰。验证后 6 个隔离任务容器均已停止（`Exited (0)`）；未清库、未删除 live 数据。隔离测试库留有 Files 行与上传会话、Identity 用户/会话、Collaboration 房间/消息 fixture；在记录时 `syncwave_files` 的 `files=103850`、`file_upload_sessions=4`。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| Files unit | **29 passed / 0 failed** | [cargo-unit-files.log](logs/cargo-unit-files.log) |
| `session_cleanup_integration`（真实临时 PostgreSQL + MinIO） | **2 passed / 0 failed**：过期 multipart 真实 abort、表单 staging 清理、会话 expired 持久化、API 状态、active 会话保留、有效引用保护、staging/original/thumbnail 孤儿清理、unmanaged 保留、真实 MinIO 失败后重试 | [cargo-session-cleanup.log](logs/cargo-session-cleanup.log) |
| `object_authorization_integration`（真实 MinIO/PostgreSQL） | **2 passed / 0 failed**：access URL TTL、2 秒 URL 过期 403、真实引用绑定、过期/错误用户/purpose grant 拒绝 | [cargo-object-authorization.log](logs/cargo-object-authorization.log) |
| `object_authorization_http_integration`（真实 Identity Bearer + Files HTTP + MinIO） | **1 passed / 0 failed**：缺失 token、真实登出后新对象请求 401、旧短 URL TTL、新登录恢复、无权限 redirect 无 Location | [cargo-object-auth-http.log](logs/cargo-object-auth-http.log) |
| Collaboration `object_grant_integration`（真实 Collaboration/Identity/Files/MinIO/PostgreSQL/Redis/NATS） | **1 passed / 0 failed**：真实消息持久化 fixture、真实 file-grants、成员移除、撤回、outbox release、Files access-url/redirect 成功与拒绝 | [cargo-collaboration-object-grant.log](logs/cargo-collaboration-object-grant.log) |
| 既有 Files 回归 | `migration_contract` **3/3**、`object_api_http_integration` **1/1**、`object_upload_integration` **7/7**、`schema_contract` **1/1**、`upload_download_integration` **2/2**，均 exit 0 | [cargo-files-regression.log](logs/cargo-files-regression.log) |
| 静态检查 | `cargo check --workspace --locked` exit 0；Files/Collaboration scoped `fmt --check` exit 0；Files clippy exit 0 无警告；Collaboration 目标测试 clippy exit 0（既有 lib 警告与任务无关，新测试无警告） | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-files.log](logs/cargo-clippy-files.log)、[cargo-clippy-collaboration-object-grant.log](logs/cargo-clippy-collaboration-object-grant.log) |
| 证据一致性检查 | **18/18** | [object-grant-cleanup-evidence-check.log](logs/object-grant-cleanup-evidence-check.log)、[check-object-auth-cleanup-evidence.js](logs/check-object-auth-cleanup-evidence.js) |
| 秘密扫描 | 75 个本地 secret 值、12 个 env 文件、34 个证据文件，**0 命中**，带凭据 URL 0 命中 | [secret-scan.log](logs/secret-scan.log)、[check-secrets.js](logs/check-secrets.js) |
| OpenSpec | 两个 change strict valid；进度 **60/126**（remaining 66，task_id=95 done=true，10.4 已勾选，10.5-10.7 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| 构建/证据清单 | 当前 Files server 构建 exit 0；分支/HEAD、目标工作树与 SHA-256 | [cargo-build-files-server.log](logs/cargo-build-files-server.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |
| Markdown 相对链接 | 见 [links-check.log](logs/links-check.log) | [links-check.log](logs/links-check.log) |

日志由 `logs/capture.js` 保存 stdout/stderr 与退出码，不包含凭据值或完整签名 URL。Files server 构建后重新创建隔离容器再运行跨服务测试。

## 4. 限制与未完成

- **消息删除/清除/物理删除/销毁**：本轮没有对应消息业务接口（8.6/8.18/7.7 等尚未实现），因此没有构造或伪造其后的对象拒绝证据。已实现/验证的是现有撤回、成员移除、真实 Identity 会话撤销、Files 绑定/引用释放与 grant/URL 过期路径。`tasks.md` 将 10.4 记为完成应理解为 Files 侧对象授权/有效期/会话与孤儿清理范围；删除/销毁场景及其 Files 引用释放继续由后续消息任务与 10.5-10.7 收口。
- **跨服务消息测试使用持久化 fixture**：`object_grant_integration` 通过真实 Identity、Files、MinIO、Collaboration HTTP 与真实 PostgreSQL/Redis/NATS 验证授权与访问，但直接插入标准 `messages`/`rooms` 行，不启动消息发送/持久化 Worker；它不是 OBJ-E2E-01 的完整发送→持久化→引用确认 E2E，不能替代 10.5/10.6。
- **未执行**：完整 Files integration/NATS/GC worker/reference 套件、独立 files-worker 进程重启、每个新端点 20 次真实调用、1/5/10 并发档、P50/P95/P99、资源/SQL EXPLAIN 预算、完整故障矩阵与最终独立验收。测试中 `gc_worker_integration`/`reference_lifecycle_integration` 未作为通过证据；本轮新增 GC 测试使用临时 PostgreSQL 数据库，避免共享测试库的既有行干扰。
- **测试桶隔离边界**：`session_cleanup_integration` 使用临时 PostgreSQL 数据库，但对象仍位于隔离的共享测试 bucket（`syncwave-files-test`）；其零宽限 orphan_sweep 只能看到临时库中的 files 行，可能清理该测试 bucket 中仅存在于其它测试库行的遗留对象。证据运行仅顺序执行自己的测试，未改动共享/ live 数据库行；未来并行运行 Files 测试时需为临时库测试提供独立 bucket。这个问题只涉及隔离测试字节，不涉及 live 用户数据。
- **授权边界**：Files 不回调 Collaboration，授权签发方按当前成员/消息事实决定是否发放短时 grant。已签发的 grant/URL 在 ≤30s TTL 内可能仍有效，不能续期；成员移除/撤回后的新授权请求不再通过。过期会话 GC 以当前锁定状态为准；并发 complete/abort 竞争矩阵未单独压测，清理失败通过真实 MinIO 错误和重复 GC 验证可重试。
- 终态 `file_upload_sessions` 行保留用于幂等状态查询，未新增过期会话行删除/保留期限；这属于后续容量/清理策略。对象完成不自动绑定消息引用仍是既有边界。

## 5. 主要文件

- [store.rs](../../../../../../syncwave-rust/services/files/src/store.rs)、[worker.rs](../../../../../../syncwave-rust/services/files/src/worker.rs)
- [session_cleanup_integration.rs](../../../../../../syncwave-rust/services/files/tests/session_cleanup_integration.rs)、[object_authorization_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_authorization_integration.rs)、[object_authorization_http_integration.rs](../../../../../../syncwave-rust/services/files/tests/object_authorization_http_integration.rs)、[object_grant_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/object_grant_integration.rs)
- [对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[Files README](../../../../../../syncwave-rust/services/files/README.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
- 本轮脚本、原始日志与检查器见本目录 `scripts/`、`logs/`。
