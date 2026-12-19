# im-files — Files 服务与平台/部署前置 Apply 证据（实现者自测）

日期：2026-12-17；执行：impl-files；分支 `refactor`；基线 revision `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交，无 commit/push/archive）。范围：`syncwave-rust/services/files/**`、`crates/platform` 的 Files 最小扩展（`Service::Files`、配置、外部 readiness 探针、telemetry filter、NATS setup example）、`deploy/compose`、`deploy/config`、项目自有本地 env（忽略，不打印）与 `docs/engineering/evidence/wechat-im-parity/im-files/files/**`。未修改 Identity/Collaboration/Realtime/Web 业务源码、OpenSpec、tasks、AGENTS 或其它 docs；未重启 Identity/Realtime；Collaboration/Outbox 的新版本与 Files 接线由 impl-collaboration-files 按 lead 窗口部署。

**结论：实现者自测 passed（见下方具体命令/退出码），不是最终独立验收结论；最终 `passed/failed/blocked` 由未参与实现的独立 Agent 在最终集成环境复验。** 本轮实现的 Files server/worker/migrate、Files DB/角色、MinIO、NATS 流/consumer/DLQ/ACL、Identity caller 与 Collaboration Files 部分已真实联通。

## 1. 实现内容

### Files crate（`syncwave-rust/services/files`）

- 二进制：`files-server`（默认 `127.0.0.1:17005`，容器 `0.0.0.0:17005`）、`files-worker`、`files-migrate`。
- 迁移 `migrations/0001_init_files.sql`：`files`、`file_references`（复合主键 `(file_id, ref_type, ref_id)`、scope/version/确认检查、`files_gc_idx`、`file_references_scope_idx`、`file_references_reserved_idx`、runtime DML GRANT）；无 FK、UUID、触发器；`room_avatar.scope_id=room_id`，`message.scope_id=room_id`，`sticker_favorite.scope_id=NULL`。
- 配置/安全：`config.rs`（Files server/worker env 校验、URL/角色 token/重复凭据/范围检查、S3 凭据不落 Debug）、`identity.rs`（真实 Identity `POST /internal/v1/auth/sessions/verify`，Files caller token）、`grants.rs`（`v1.<b64url(payload)>.<b64url(hmac)>`，HMAC-SHA256 覆盖原始 payload 字节；严格 claims `v/iss/aud/sub/sid/fid/purpose/iat/exp` + 可选 `jti`；TTL≤30s；常量时间；过期/绑定失败分层）。
- 上传：`POST /v1/files`（Bearer 必须先于读 body；`X-Syncwave-Purpose`、percent-encoded `X-Syncwave-Filename` 净化、必需 `Content-Length`；message ≤25MiB、sticker/room_avatar ≤5MiB；`BufWriter` 流式写 MinIO staging + 本地临时文件，逐块计数；不整文件内存缓冲）；服务端嗅探 + 完整解码 PNG/JPEG/GIF/WebP（单边≤8192、总像素≤16,777,216、帧≤120、累计解码≤67,108,864）；拒绝 SVG/HTML/XHTML/XML/JS/CSS；通用文件 `application/octet-stream`；缩略图重编码 PNG 长边≤320（best-effort，失败 `has_thumbnail=false` 不阻塞）；staging→original copy→DB ready（仅 ready 后 201）；失败/取消/长度不一致清理并标记 deleting。
- 读取：`GET /v1/files/{id}`、`POST /v1/files/metadata`（≤50，grant 仅 JSON body）、`GET .../content`（单段 Range/If-Range/If-None-Match、200/206/304/416、强 ETag、nosniff/沙箱 CSP/no-referrer/private no-store、安全 inline/attachment、不重定向 MinIO）、`GET .../thumbnail`；绑定文件（`bound_at` 非空）owner 也需 grant；grant 头 `X-Syncwave-File-Grant`；过期有效 grant 401 `file_grant_expired`，其它无权/缺失统一 404 `file_not_found`；不读 MinIO 即拒绝。
- 内部：`POST /internal/v1/files/references/reserve`（仅 Collaboration 服务 token；版本幂等/更高版本重置/更低版本 409/原子失败；message/room_avatar/sticker_favorite 用途、owner、purpose、安全位图规则；无 confirm/release HTTP）。
- Worker：真实 NATS JetStream 消费者（`SYNCWAVE_FILES_REF_EVENTS` + `files-reference-reconciler`）：confirm/release/scope.release 事件（schema 2、严格 envelope/data、版本守卫、scope 只删 message+room_avatar、保留 sticker_favorite、ACK 仅在 DB 提交后、毒事件先持久发布 `events.files.dlq` 后 ACK、DLQ 失败 NAK）；超 horizon 未确认预留调用 Collaboration verify 真实对账（active→确认、inactive→释放、失败保持）；GC（deleting、uploading 宽限、未绑定 24h、已释放 7d、周期 5min、批次 100；先对象后 DB 行、失败保持 deleting、引用保护、GC/reserve 行锁；只扫 `staging/original/thumbnail/` 自有前缀）。默认值按 design 冻结，测试可配置范围内覆盖。
- 未实现（按范围）：`user_sticker_favorites`/收藏 API/UI/v4/收藏 verify 用户链路（仅 `sticker_favorite` ref/purpose 接口预留）；病毒扫描/配额/限流/用户或管理员硬删；原始图片 EXIF/GPS 脱敏（已记录债务）。

### 依赖与许可

- 新增/固定依赖（见根 `Cargo.toml` 精确版本与 `Cargo.lock`）：`object_store = 0.12.4`（Apache-2.0，`aws` feature、外置 `reqwest 0.12`+`ring`；真实 MinIO 读写/删除/列举/multipart 已实测；未自研 S3 签名）、`image = 0.25.10`（MIT/Apache-2.0；仅启用 png/jpeg/gif/webp）、`tempfile = 3.27.0`（MIT/Apache-2.0）、`bytes = 1.12.2`（MIT，已在锁文件中）。其余复用既有 workspace 依赖（reqwest、hmac、sha2、base64、hex、subtle、async-nats、sqlx、axum、chrono、serde、tracing、url、futures-util）。
- 选择 `object_store` 而非 `aws-sdk-s3`：为设计允许的备选真实对象存储库，依赖树更小且与现有 `reqwest 0.12`/`ring` 兼容，避免 `aws-lc-rs` 在本机 slim Rust 镜像无 cmake 的构建问题；已用真实 MinIO 验证。MinIO 服务镜像沿用 lead 冻结的 `minio/minio:RELEASE.2025-07-23T15-54-02Z` 固定 digest（upstream AGPL-3.0，基础设施独立进程未修改），NATS/PostgreSQL 沿用既有镜像。

### 平台/部署前置

- `crates/platform`: `Service::Files`（name `files`、port `17005`、DB `syncwave_files`/runtime `syncwave_files_runtime`/migrator `syncwave_files_migrator`、`SYNCWAVE_FILES_MIGRATE_POSTGRES_URL`）；`Config` 强制 Files 只接 PostgreSQL 并拒绝 Redis/NATS 误配；`health::ExternalProbe` + `Dependencies::register_probe`（真实 required `object_storage` 探针并入 `/health/ready`，失败 503）；telemetry filter 增加 `syncwave_files`。
- `deploy/compose`: 新 MinIO 服务（固定镜像 `minio/minio:RELEASE.2025-07-23T15-54-02Z@sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0`，API/console `127.0.0.1:29000/29001`，独立 `minio_data` 卷）；Postgres init/roles 增加 `syncwave_files` DB 与 runtime/migrator 角色（幂等 `provision-p1-roles.sql/.sh`）；NATS `nats.conf` 增加 `files` 最小权限用户与 outbox 的 `events.files.file_reference.>`/Files stream-info ACL；`provision-files-minio.sh` 幂等创建私有 bucket 与 per-bucket 最小权限用户；`nats_p1_setup` example 创建 Files streams/consumer/DLQ。
- `deploy/config`: 新增 `files.env.example`、`files.worker.env.example`、`files.migrate.env.example`；更新 `development.env.example` 与 `collaboration.env.example`（占位，无真实秘密）；`identity.env.example` 的 Files token 占位由 lead/Identity owner 添加。本地忽略 env：`syncwave-rust/files.local.env`、`files.worker.local.env`、`files.migrate.local.env`、`files.tests.local.env`；`.env` 追加 Files/MinIO/NATS 键（均不打印）。

## 2. 真实资源状态

- PostgreSQL：`syncwave_files` 已创建；`syncwave_files_runtime`/`syncwave_files_migrator` 均为 NOSUPERUSER/NOCREATEDB/NOCREATEROLE/NOREPLICATION；runtime 只 CONNECT 自身库/无 schema CREATE/无跨库（identity 库连接被拒绝）；migrator 可 CREATE。迁移 `_sqlx_migrations` version 1 success；表 2；FK=0、UUID=0、用户触发器=0；runtime DML 两表；索引/referenced 索引齐全。日志：`logs-provision-roles.txt`、`logs-db-roles-verify.txt`、`logs-files-migrate.txt`、`logs-migration-verify.txt`。
- MinIO：项目自有 `syncwave-s1-20261215-minio-1`，127.0.0.1:29000/29001，固定 digest，独立卷 `syncwave-s1-20261215_minio_data`；bucket `syncwave-files` 与 `syncwave-files-test` 均 private；服务用户 `syncwave-files-service`/`syncwave-files-test` 分别绑定单 bucket policy；实读私有、匿名 HTTP 403、跨 bucket/列举他人 bucket 被拒；Files 不使用 root。日志：`logs-minio-up.txt`、`logs-minio-provision.txt`、`logs-minio-verify.txt`。
- NATS：项目 `syncwave-s1-20261215-nats-1` 以新 `nats.conf`/`NATS_FILES_PASSWORD` 重建（保留 `nats_data` 卷）；`SYNCWAVE_FILES_REF_EVENTS`（`events.files.file_reference.>`，7d/32MiB/256KiB）、`SYNCWAVE_FILES_REF_DLQ`（`events.files.dlq`，7d/16MiB）、durable `files-reference-reconciler`（All/显式 ACK/ack_wait 30s/max_deliver 10）已创建；outbox/files/realtime ACL 经真实测试负向验证（files 不能读 collaboration/realtime 流、files 不能发布引用/协作事件、realtime 不能读 Files 流、outbox 可发布引用事件）。`max_file_store` 保持 256MB，配置的流容量上限合计 144MiB（64+32+32+16MiB），NATS 卷当前实际使用约 64.5MiB；未挤占现有 collaboration/realtime 流。日志：`logs-nats-recreate.txt`、`logs-nats-setup.txt`、`logs-nats-streams.txt`、`logs-nats-events.txt`、`logs/live-resources.txt`。
- 运行服务：`syncwave-s1-files-app`（`127.0.0.1:17005`，容器名供 Collaboration `SYNCWAVE_FILES_INTERNAL_URL=http://syncwave-s1-files-app:17005`）、`syncwave-s1-files-worker-app` 稳定命名；`/health/live` 200、`/health/ready` 200 且 checks 含 required `postgres`+`object_storage`；Identity/Collaboration/Realtime（17001–17004）健康 200。日志：`logs-files-server-start.txt`、`logs-files-worker-start.txt`、`logs-health-after-nats.txt`、`logs-health-final.txt`。
- 身份/服务 token 对齐：`identity.local.env` 的 `SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN` = Files `files.local.env` 的 `SYNCWAVE_IDENTITY_SERVICE_TOKEN`；`collaboration.local.env` 的 4 个 Files 键与 `files.local.env`/`files.worker.local.env` 匹配（lead 写入，未打印）。

## 3. 真实测试与结果

工作目录：`/mnt/c/Project/开发项目/devSphere/syncwave-rust`；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；项目网络 `syncwave-s1-20261215_default`。日志均在证据目录。

| 检查 | 命令/入口 | 结果 |
| --- | --- | --- |
| 编译 | `cargo check -p syncwave-files --all-targets --features integration --locked` | exit 0（`logs-check-sixth.txt`） |
| 构建 | `cargo build -p syncwave-files --bins --locked`；`cargo build -p syncwave-platform --example nats_p1_setup --locked` | exit 0（`logs-build-syncwave-files.txt`、`logs-build-nats-setup.txt`） |
| fmt | `cargo fmt -p syncwave-files -p syncwave-platform -- --check` | exit 0（`logs-fmt-check.txt`） |
| clippy | Files（`--all-targets --features integration -D warnings`）、platform（`--all-targets -D warnings`） | 均 exit 0（`logs-clippy-files.txt`、`logs-clippy-platform.txt`） |
| Files 测试 | `cargo test -p syncwave-files --features integration --locked -- --test-threads=1` | exit 0：**30 passed / 0 failed**（17 unit + 13 integration：gc 4、migration 2、nats 2、reference 2、schema 1、upload 2）（`logs-files-all-tests.txt`） |
| Platform 测试 | `cargo test -p syncwave-platform --locked -- --test-threads=1`（项目网络） | exit 0：**16 passed / 0 failed**（lib 5、http_contract 3、rules 8，含 Files Service/Config/migrator 与外部探针健康测试）（`logs-platform-tests.txt`） |
| 真实 HTTP smoke | 真实 Identity 注册/登录，Files 上传/读取/Range/ETag/304/416/缩略图/metadata/负向/内部 reserve/缺 Content-Length | **28/28 pass**（`logs-files-http-smoke.txt`） |
| Files↔Collaboration E2E | 真实账号/好友/房间、文件消息发送（真实 reserve）、Outbox→NATS→worker confirm、真实 `/v1/file-grants` 读取、撤回后新 grant 拒绝/旧 grant 30s 窗口/过期 401、真实 Collaboration verify、普通文件消息、群头像设置/读取/拒绝/清空 | **31/31 pass**（`logs-files-collab-e2e.txt`） |
| Worker 对账 E2E | 临时额外 worker（reconcile_after=0，1s 周期）→ 真实 Collaboration verify：active room_avatar 预留被确认、不存在 message 的预留被释放 | **7/7 pass**（`logs-reconcile-e2e.txt`） |
| 故障/启动 | 临时 Files server 真实 object_storage 权限撤销：ready 200→503（postgres ok/object_storage unavailable）→恢复 200，live 仍 200；缺少 bucket 启动 exit 1 `files_object_storage_startup_failed` 且不建桶；worker 缺 stream/缺 bucket/错 NATS 密码/NATS 不可达均 exit 1 稳定 code | 通过（`logs-fault-tests.txt`） |
| SQL/EXPLAIN | 临时 DB 播种 100,000 files + 195,000 file_references（150k message + 10k room_avatar + 5k sticker_favorite + 30k 旧未确认），24 个运行时 SQL 形状 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` | 见 `logs-explain-selftest.txt` 与 `logs/explain/`；所有 Files 业务查询走索引，点查/唯一键/索引范围 0.07–0.68ms，GC 分支 0.1–19.5ms；无业务表 Seq Scan（F20 仅 `pg_authid` 系统表小扫描） |
| 秘密扫描 | 扫描证据/配置/源码中本地 50 个密码/token/secret 值与 bearer/grant/access/ticket 模式 | 干净：`SECRET_SCAN clean files_scanned=100 secrets_checked=50`（`logs-secret-scan.txt`） |

### 说明与失败后修复的中间记录

- 初次 `cargo check` 的编译错误（image/object_store API、测试类型等）已修复，最终构建/测试为上述通过结果；中间日志 `logs-check-*.txt` 仅保留调查历史。
- 真实 smoke 发现并修复了一个真实缺陷：无 `If-Range` 时 `Range` 未被采纳（原条件误把 `If-Range` 缺失当作不匹配）；修复后 206/416/If-Range 行为全部通过（`http.rs`，日志 `logs-files-http-smoke.txt`）。
- 初版 GC 候选单条 OR 查询在 100k/195k 种子上出现 `files`/`file_references` Seq Scan 且耗时 372.7ms；已改为四个索引友好分支（状态/宽限分别查询，合并去重并保持批量上限）并在同一 100k 种子上复测为 0.1–19.5ms、无 Seq Scan（`logs/explain/SUMMARY.md`、`SQL-INVENTORY.md`）。正式索引仍为 design 冻结的三个，无新增索引。
- 平台 `http_contract` 中 Redis `127.0.0.1:1` 的既有测试在 `--network host` 下因当前 WSL 对低位端口的静默丢弃而超时；在项目网络（与项目既有 pin/collab 测试命令相同的 `--network syncwave-s1-20261215_default`）下 16/16 通过，未修改该既有测试断言。

## 4. SQL/EXPLAIN 摘要

完整清单：`SQL-INVENTORY.md`；原始计划与汇总：`logs/explain/SUMMARY.md`、`logs/explain/*.json|*.raw.txt`。关键结果（100k Files / 195k refs，PostgreSQL 17）：
- F04/F05/F06 点查与批量文件读取：0.075–0.104ms，`files_pkey` Index Scan。
- F01/F02/F03 上传/最终化/失败标记、F07–F14 reserve/confirm/release/scope/unconfirmed：0.105–0.676ms，主键/复合主键/`file_references_scope_idx`。
- F15 未确认对账选择：0.168ms，`file_references_reserved_idx` + LIMIT。
- F16a-d GC 候选（四分支）：0.097ms（deleting/uploading，`files_gc_idx`）、19.465ms（ready unbound，`files_gc_idx`+`file_references_pkey`）、13.865ms（ready released），均无 Seq Scan、有界 LIMIT。
- F17/F18 GC 锁行/引用存在性/标记/删行：0.119–0.446ms，主键/复合主键。
- 未做：1/5/10 并发 ≥1000 样本的 P99、100k 真实 MinIO 对象、GC/worker 吞吐与连接/锁资源的完整预算；由最终集成/独立验收执行，本自测不冒充该预算已通过。

## 5. 完成范围与剩余/未验证项

**Files 侧已完成并真实验证**：上传/读取/缩略图/Range/ETag/安全头/错误分层、owner-unbound 与绑定后 grant、owner 无永久豁免、真实 Identity 会话验证、真实 grant 验证与 30s 窗口、内部 reserve 版本/原子性、`sticker_favorite` 接口契约、真实 NATS 事件消费/版本守卫/DLQ/ACL/worker 重启级幂等（测试内启动停止 worker）、真实 Collaboration verify 对账 active/inactive、GC 引用保护/宽限/对象先于行/删除失败重试/GC-reserve 竞态/孤儿对象（仅自有前缀）/ready 缺失对象读取异常、真实 PG/MinIO 迁移与角色、MinIO/NATS/平台健康与故障启动、SQL/EXPLAIN、秘密扫描。

**未做/后续项（不在本轮或属其它 owner）**：
- 最终独立验收与 S7 统一复核未执行；本报告仅为实现者自测。未提交/推送/归档；未生产部署/回滚演练。
- Realtime WS v3、Web/Electron Files UI/IPC、Identity caller 的最终集成验收归各 owner（Identity caller 与 Collaboration Files/0006/Outbox 已由对应 owner 实现并由本 E2E 真实验证）；`sticker_favorite` 用户收藏链路、收藏表/UI/sync v4 归后续 `im-stickers`，无用户 E2E。
- 未在本轮自测执行真实 MinIO/PostgreSQL 容器停止-恢复两轮：已用临时 Files server 的真实 MinIO 权限撤销证明 ready 503/恢复 200、缺 bucket 启动失败不建桶、worker 依赖失败安全退出；容器级停机恢复留给最终独立验收。
- 缩略图 best-effort 失败分支（保留安全原图 `has_thumbnail=false`）代码/日志路径已实现，但未用真实失败注入端到端验证成功缩略图以外的失败路径；正常缩略图成功路径已多次验证。
- 性能预算（100k 真实 MinIO 对象、1/5/10 并发≥1000 样本、P50/P95/P99、资源/连接/锁、字节传输 1KiB/1MiB/10MiB/25MiB 边界）与 100k 真实对象种子归最终独立验收；本轮只有 DB 100k/195k 播种 EXPLAIN ANALYZE 与单次执行时间。
- Worker reconcile 的实盘测试通过临时额外 worker（`reconcile_after=0`、1s 周期）完成；live worker 的默认 1h horizon/5min 周期未等待。对账失败保持预留由真实不可达 verify 测试（`reference_lifecycle_integration`）。
- 原始图片 EXIF/GPS 保留、病毒扫描、配额、限流、用户删除、管理员硬删按设计不实现；`sticker_favorite` 的 verify 不在本轮（Files worker 仅核对 message/room_avatar，favorite 预留保持）。
- dev DB/测试 bucket 留有本轮 smoke/E2E 测试账号/房间/文件/引用数据（未提供删除/清理 API；仅测试 bucket 对象可被 GC/人工处理）；未影响其它项目数据/端口/容器；未触碰 19000/19001。

## 6. 证据索引

- 报告与清单：`REPORT.md`、`SQL-INVENTORY.md`、`logs/explain/SUMMARY.md`。
- 资源：`logs-provision-roles.txt`、`logs-db-roles-verify.txt`、`logs-minio-up.txt`、`logs-minio-provision.txt`、`logs-minio-verify.txt`、`logs-files-migrate.txt`、`logs-migration-verify.txt`、`logs-nats-recreate.txt`、`logs-nats-setup.txt`、`logs-nats-streams.txt`、`logs/live-resources.txt`。
- 构建/静态：`logs-check-sixth.txt`、`logs-build-syncwave-files.txt`、`logs-build-nats-setup.txt`、`logs-fmt-check.txt`、`logs-clippy-files.txt`、`logs-clippy-platform.txt`。
- 测试：`logs-files-all-tests.txt`、`logs-platform-tests.txt`、`logs-files-http-smoke.txt`、`logs-files-collab-e2e.txt`、`logs-reconcile-e2e.txt`、`logs-fault-tests.txt`、`logs-explain-selftest.txt`、`logs-secret-scan.txt`。
- 指纹/修订：`logs/revision-and-status.txt`、`logs/workspace-fingerprint.txt`。
- 脚本：`scripts/`（env provisioning、DB/MinIO/NATS 校验、迁移/健康/故障/smoke/E2E/reconcile/EXPLAIN/secret scan/snapshot；`scripts` 只引用 key 名或读取本地 env 内部使用，不含真实秘密值）。
