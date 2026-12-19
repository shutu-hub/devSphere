# openim-im-parity Phase 10：真实 MinIO 故障/重启、上传取消、过期清理与访问控制（任务 10.7）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 10.7。状态：**任务 10.7 已通过真实隔离 MinIO 容器停止/重启、真实 Files 路由/Service/S3Client、生产 `worker::gc_cycle` 和真实 Identity/PostgreSQL 验证**。本轮未新增生产 Rust 逻辑、迁移或运行时依赖；新增一个默认 ignored 的协调测试及其 Cargo target、宿主机协调脚本、证据和文档。未提交/推送/归档/部署；未重启或切换 live。

关联：[对象/文件契约](../../../../../../docs/engineering/openim-object-files-contract.md)、[对象验收计划](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[Files 服务说明](../../../../../../syncwave-rust/services/files/README.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮范围与实现

- **真实故障/重启**：新增 [minio_fault_restart_integration.rs](../../../../../../syncwave-rust/services/files/tests/minio_fault_restart_integration.rs)（Cargo target 默认 ignored）。测试进程不持有 Docker 权限；它通过 `SYNCWAVE_TEST_MINIO_FAULT_DIR` 下的同步请求/应答文件请求宿主机协调器 [run-minio-fault-restart.sh](scripts/run-minio-fault-restart.sh) 真实停止、再真实启动隔离 `syncwave-jw-minio`，等待 MinIO 端口重新就绪后才继续恢复断言。
- **真实操作对象**：测试使用当前 Files HTTP router/`FilesService`、真实 `S3Client`/MinIO、真实 S3 POST policy 与 presigned part PUT、真实 Identity 注册/登录、真实 PostgreSQL Files 库，以及生产 `worker::gc_cycle`。不是 mock、内存替身或固定成功响应。
- **覆盖范围**：MinIO 停机期间 multipart initiate/complete、form complete、授权内容读取、上传取消（DELETE abort）和过期会话 GC 的失败语义；MinIO 重启后的同一会话/请求恢复、真实字节读取、真实 MinIO multipart 清理；未授权/未认证请求不得成功。
- **未新增生产功能**：本轮只新增测试、测试 target、协调器与文档，不修改 Files 生产实现、数据库迁移或依赖。测试默认不运行，必须在隔离栈中由协调器串行执行。

## 2. 真实依赖与环境

- 隔离网络 `syncwave-jw-isolated`；真实 MinIO `RELEASE.2025-07-23T15-54-02Z`、Redis 7.4.11、真实 `identity-server` 复用既有隔离任务容器。
- 新建独立 PostgreSQL 17.11 容器 `syncwave-jw-regression-107-postgres`，创建全新的 `syncwave_files`/`syncwave_collaboration` 数据库、runtime/migrator 角色和 fixture admin，执行 Files 3 个与 Collaboration 11 个当前迁移；开始时 `files_rows=0`、`file_references=0`、Collaboration pending outbox=0。
- 新建独立 NATS 2.11.17 容器/卷 `syncwave-jw-regression-107-nats`，从空状态重建 stream/消费者。本任务不使用 Collaboration/消息 worker 进程，也不把消息主链行为计入 10.7 通过项。
- 当前 Files server 作为隔离栈进程存在但 10.7 协调测试使用同代码路径的 in-process router/Service；GC 由测试进程调用生产 `worker::gc_cycle`，使用真实 PostgreSQL 连接池和真实 MinIO。没有启动独立长驻 Files worker 容器；这是本任务的范围边界，不是替代依赖。
- 版本、二进制 SHA-256、数据库起始/测试后计数见 [environment.log](logs/environment.log) 与 [environment-posttest.log](logs/environment-posttest.log)。live `syncwave-s1-*` 全部保持 `Exited (255)`；并行 `social-it-*`/`syncwave-social-it-*` 未被触碰；任务容器在验证后停止，见 [stop-isolated-minio-fault-stack.log](logs/stop-isolated-minio-fault-stack.log)。

## 3. 真实验证结果

| 验证 | 命令/结果 | 日志 |
|---|---|---|
| 真实 MinIO 停机/重启协调测试（显式 `--ignored`） | `cargo test -p syncwave-files --features integration --locked --test minio_fault_restart_integration -- --ignored --test-threads=1 --nocapture`：**1 passed / 0 failed**；测试内 MinIO 停止/重启请求均获真实协调器确认；`unauthorized_denied_requests=9`、`unauthorized_successes=0` | [cargo-minio-fault-restart.log](logs/cargo-minio-fault-restart.log) |
| 定向 Files 真实回归 | 七个 target 共 **19 passed / 0 failed**：`gc_worker` 4、`object_api_http` 1、`object_authorization_http` 1、`object_authorization` 2、`object_upload` 7、`session_cleanup` 2、`upload_download` 2；无 ignored 过滤项 | [cargo-files-cancel-expiry-access.log](logs/cargo-files-cancel-expiry-access.log) |
| Files unit | `cargo test -p syncwave-files --lib --locked`：**30 passed / 0 failed** | [cargo-unit-files.log](logs/cargo-unit-files.log) |
| 静态检查 | `cargo check --workspace --locked`、Files/Collaboration scoped `cargo fmt -- --check`、Files `clippy --features integration --tests --locked` 均退出 0；clippy 无新增警告 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-files.log](logs/cargo-clippy-files.log) |
| 环境与 live 边界 | 真实版本为 PostgreSQL 17.11 / MinIO RELEASE.2025-07-23T15-54-02Z / Redis 7.4.11 / NATS 2.11.17；MinIO 在测试前可用、停机后重启并恢复 `running=true`；live 保持 `Exited (255)`、social-it 未触碰 | [environment-posttest.log](logs/environment-posttest.log)、[stop-isolated-minio-fault-stack.log](logs/stop-isolated-minio-fault-stack.log) |

定向回归覆盖已有取消/过期/授权/GC 行为：`object_upload_integration` 的 abort/expiry 幂等和拒绝新工作、multipart 服务重启与 MinIO 先完成后的恢复；`object_authorization*` 的绑定/错误/过期 grant、短时 URL TTL 与真实 Identity 会话撤销；`session_cleanup_integration` 的过期会话 abort、staging 清理、引用保护与真实 MinIO 失败后重试；`gc_worker_integration` 的删除失败重试、引用保护和并发 reserve；`upload_download_integration` 的真实上传/读取/授权。它们都是在当前真实 PostgreSQL/MinIO/Identity 上执行，不是模拟。

## 4. 故障矩阵与权限断言

| 阶段 | 调用 | 预期/实际 |
|---|---|---|
| MinIO 停机前 | 真实写入 ready 文件；创建取消会话、过期会话、待完成会话；form 真实上传对象但未 complete | 文件/对象可读，会话创建/分片上传成功 |
| MinIO 停机 | 新 multipart initiate | HTTP 503 `dependency_unavailable`，不创建成功会话 |
| MinIO 停机 | 已上传分片的 complete | HTTP 503 `dependency_unavailable`，会话 `state=open`、文件 `state=uploading`，不产生 ready |
| MinIO 停机 | form complete | HTTP 503 `dependency_unavailable`，不产生 ready |
| MinIO 停机 | owner 已 ready 文件 content 读取 | HTTP 503 `dependency_unavailable`，不返回陈旧成功 |
| MinIO 停机 | owner DELETE 取消会话 | HTTP 503 `dependency_unavailable`，会话仍 `open` |
| MinIO 停机 | `worker::gc_cycle` 清理过期会话 | `sessions_expired=0`、`sessions_deferred=1`，会话仍 `open`，MinIO multipart 尚未被错误删除 |
| MinIO 停机 | 无 token / 另一用户访问内容、上传状态、access-url、DELETE、form complete | 全部 401/404；共 6 个拒绝响应 |
| MinIO 重启后 | 失败的 multipart initiate 重试 | HTTP 201，可继续对象流程 |
| MinIO 重启后 | complete 待完成会话 | HTTP 200，文件字节与原 PNG 一致 |
| MinIO 重启后 | form complete | HTTP 200，文件字节与原 PNG 一致 |
| MinIO 重启后 | DELETE 取消会话 | HTTP 204；状态 `aborted`；真实 `list_parts` 返回 `NoSuchUpload` |
| MinIO 重启后 | `worker::gc_cycle` 重试 | `sessions_expired=1`、`sessions_deferred=0`；会话 `expired`；真实 MinIO multipart 已清理 |
| MinIO 重启后 | owner 读取既有 ready 文件 | HTTP 200，字节一致 |
| MinIO 重启后 | 重复无 token / 另一用户访问 | 全部 401/404；再增加 3 个拒绝响应 |

合计 9 个未授权/未认证请求（停机期间 6 个、重启后 3 个）全部被拒，`unauthorized_denied_requests=9`、`unauthorized_successes=0`。测试断言任一 2xx 即失败。真实协调器输出明确记录 `minio_stop_requested=true`、`minio_stopped=true`、`minio_start_requested=true`、`minio_restarted=true`；停机期间测试实际观察到的 S3/对象错误证明不是在 MinIO 可用时走普通成功路径。

## 5. 环境、隔离与清理

- 测试前 base MinIO/Identity/Redis/PostgreSQL 可用；协调测试实际停止并重启 `syncwave-jw-minio`，测试结束后 `minio_container_running=true`。posttest 记录：`files_migrations=3`、`files_rows=0`、`file_refs_total=0`、`file_refs_unconfirmed=0`、`upload_sessions=2`（定向通用测试保留的隔离行）、`collaboration_migrations=11`、`collaboration_outbox_pending=0`。
- 验证结束后停止 107 PostgreSQL/NATS/Files 与 base 任务容器；未触碰 live `syncwave-s1-*` 或运行中的 social-it 栈。
- 初始与 posttest 证据分别见 [start-isolated-minio-fault-stack.log](logs/start-isolated-minio-fault-stack.log)、[environment-posttest.log](logs/environment-posttest.log)；最终停止见 [stop-isolated-minio-fault-stack.log](logs/stop-isolated-minio-fault-stack.log)。

## 6. 证据脚本与入口

- 新增协调测试：[minio_fault_restart_integration.rs](../../../../../../syncwave-rust/services/files/tests/minio_fault_restart_integration.rs)；Cargo target：[Cargo.toml](../../../../../../syncwave-rust/services/files/Cargo.toml)。
- 真实 MinIO 停止/启动协调器：[run-minio-fault-restart.sh](scripts/run-minio-fault-restart.sh)。
- 隔离栈：[start-isolated-minio-fault-stack.sh](scripts/start-isolated-minio-fault-stack.sh)、[stop-isolated-minio-fault-stack.sh](scripts/stop-isolated-minio-fault-stack.sh)；Files 定向 runner：[run-cargo-files-regression.sh](scripts/run-cargo-files-regression.sh)；环境探针：[probe-environment.sh](scripts/probe-environment.sh)。
- 原始日志：[cargo-minio-fault-restart.log](logs/cargo-minio-fault-restart.log)、[cargo-files-cancel-expiry-access.log](logs/cargo-files-cancel-expiry-access.log)、[cargo-unit-files.log](logs/cargo-unit-files.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-clippy-files.log](logs/cargo-clippy-files.log)、[environment.log](logs/environment.log)。
- 证据校验/扫描/清单：[minio-fault-evidence-check.log](logs/minio-fault-evidence-check.log)、[links-check.log](logs/links-check.log)、[secret-scan.log](logs/secret-scan.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。

## 7. 边界与未执行项

- 任务 10.7 的明确范围是真实 MinIO 故障/重启、上传取消、过期清理和访问控制；本证据不把它冒称为完整 OBJ-FAULT-01。未执行 PostgreSQL 故障/重启、Files server/worker 进程崩溃、超时/5xx 系统性注入。
- 未执行每端点 20 次真实调用、1/5/10 并发档、P50/P95/P99、性能/EXPLAIN 或最终独立验收。
- 未实现或验证 8.6/8.18/7.7 的消息删除/清除/物理删除/销毁接口，故这些动作后的对象拒绝仍保持未验证。
- 协调测试依赖宿主机 Docker 权限停止隔离 MinIO；默认 ignored，不能与并发使用同一 MinIO 的测试同时运行。GC 由测试进程调用生产 `worker::gc_cycle`，不是独立长驻 worker 进程；该实现者自测也不替代未参与实现的最终独立验收。
- 未提交、未推送、未归档、未部署、未重启或切换 live，未清理/覆盖用户数据。
