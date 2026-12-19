# im-files Collaboration 实现与真实联调自测报告

- Owner：`impl-collaboration-files`（Collaboration 服务实现 owner）
- 时间（UTC）：2026-12-17T07:00–07:15 左右（迁移/重建 06:50–06:52 UTC）
- 分支：`refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；本轮改动全部未提交（工作区 `syncwave-rust/services/collaboration/` 与证据目录未跟踪/未提交）。
- 结论（仅实现者自测，不是独立验收）：im-files 任务组 4（除 sticker_favorite/收藏）的 Collaboration 侧代码、迁移、接口、事件、真实 PG/Identity/Files/MinIO/NATS 联调与回归在 live 环境完成且通过；独立 Verification（任务组 7）和 Web/Realtime 其它 owner 的最终验收仍未执行，本报告不宣称整体 `passed`。
- 约束遵守：未修改 `syncwave-rust/services/files/**`、`identity/**`、`realtime/**`、`syncwave-web/**`、平台/根 Cargo/部署/共享 env、G2/pin/OpenSpec/tasks/AGENTS/其他 docs；未提交/推送/归档/生产部署；未触碰其他项目容器/端口/卷；证据/日志未打印密码、token、DSN、grant secret（仅布尔/键名/计数/非秘密 id）。

## 1. 改动文件

源码/迁移（`syncwave-rust/services/collaboration/`）：

- 新增 `migrations/0006_room_avatar.sql`：仅 `ALTER TABLE rooms ADD COLUMN avatar_file_id bigint` + `rooms_avatar_positive`/`rooms_direct_no_avatar` CHECK；无 FK/索引/新表/默认值/触发器；未改 `0001`–`0005`。
- 新增 `src/content.rs`：四类消息校验（`text/plain` 保持；`image/file/sticker` 严格规范紧凑 JSON 单 `file_id`，≤8192，非法/额外字段/数字 id/多文件/URL/元数据/非规范空白均 `invalid_content`；未知类型 `invalid_content_type`）；纯函数单元测试。
- 新增 `src/files.rs`：Files reserve 客户端（`POST /internal/v1/files/references/reserve`，Bearer 服务 token，连接 2s/总 5s、no redirect/no_proxy、响应 ≤64KiB、错误仅低基数日志，4xx→`file_unavailable`、传输/5xx/畸形→`dependency_unavailable`）；HMAC file grant 签名器（`v1.<b64url(payload)>.<b64url(HMAC-SHA256 raw payload bytes)>`，claims 仅 `v/iss/aud/sub/sid/fid/purpose/iat/exp`，TTL=30s，`expires_at` UTC RFC3339）；单元测试按 Files 契约独立验签。
- 新增 `src/file_refs.rs`：`POST /v1/file-grants` 签发（message/room_avatar 上下文当前事实校验、≤50、严格 body、拒绝项省略、不调 Files、授予文件级 grant）与 `POST /internal/v1/file-references/verify`（Files caller 专用、1..50、message/room_avatar `active/current_version`、每项必回、`sticker_favorite` 稳定 400）。
- `src/config.rs`：新增必填 `SYNCWAVE_FILES_INTERNAL_URL`、`SYNCWAVE_FILES_SERVICE_TOKEN`、`SYNCWAVE_FILES_READ_GRANT_SECRET`、`SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN` 及根 URL/token/互异校验（缺/错/重复启动失败，值不打印）。
- `src/error.rs`/`src/service.rs`：新增 `invalid_content`(400)、`file_unavailable`(409)；`SendMessageInput` 四类内容校验、文件消息快速幂等预检查（同键原 ACK 跳过 Files/异指纹冲突）、事务外预生成 `message_id`+Files reserve、本地事务锁房间复验内容/权限/禁言/好友门禁、写 message/room_seq/room_events/`message.created` + 同事务 `file.reference.confirmed`（事务内无网络调用）；撤回清空 content 保留类型/version+1 并同事务写 `message.updated`+`file.reference.released`；`PATCH /v1/rooms/{id}` 扩展 `avatar_file_id`（string|null|缺省）与 `expected_profile_version` 守卫、事务外 reserve（仅新非空头像）、事务内复验写入+confirm/release、no-op 不调 Files/不发事件、清空不依赖 Files；群解散同事务写一条 `file.scope.released`（scope_type=room）；RoomSummary/RoomDetail/`/v1/sync` 增加 `avatar_file_id`。
- `src/http.rs`：`POST /v1/file-grants` 外部路由；内部路由按 caller token 拆分（Realtime caller 仅既有内部发送/已读/快照/sync；Files caller 仅 verify；互调 401）；`PATCH /v1/rooms/{id}`/发送/内部发送接入 Files 客户端与 generator；`build_router_with_generator_and_files_url`（`lib.rs`，仅测试用来真实指向不可达 Files 验证 fail-closed/旧 ACK）。
- 新增 `src/files.rs` grant 签发与 `src/file_refs.rs` 之外，`src/lib.rs` 模块注册与隐藏测试装配入口；`src/outbox.rs` 新增 `file.reference.confirmed/released/scope.released` → `events.files.file_reference.*` 映射（绝不进 `events.collaboration.>`）、envelope 严格 8 字段/schema 2 提取为测试覆盖函数、启动校验 `SYNCWAVE_FILES_REF_EVENTS` stream（缺失 `outbox_files_stream_unavailable` 可见失败）。
- `README.md` 更新 im-files 契约/配置/事件说明。
- 测试：`tests/files_integration.rs`（新增 6 个真实集成测试）、`tests/outbox_files_e2e.rs`（新增，`#[ignore]` 需 live worker，显式运行通过）；`tests/migration_contract.rs`、`tests/schema_contract.rs` 增加 0006/头像约束/fresh/legacy/runtime 权限断言；`tests/group_management_integration.rs`、`tests/pin_integration.rs` 因解散新增必需 `file.scope.released` 更新为精确断言（room.member.changed 1 条 + file.scope.released 1 条及其 payload，不放宽/不删除 Files 事件）；`tests/contacts_integration.rs`、`group_management_integration.rs` 的零副作用全局计数改为按测试用户/房间作用域计数，避免并发 live 流量导致误报（语义不变）。
- 未改：`0001`–`0005`、OpenSpec tasks/specs/design、其他服务、部署/共享 env。

## 2. 冻结契约实现摘要

- env 对齐（`logs/env-alignment.log`，仅 match/MISMATCH）：`SYNCWAVE_FILES_INTERNAL_URL=http://syncwave-s1-files-app:17005`；`SYNCWAVE_FILES_SERVICE_TOKEN`=Files `SYNCWAVE_FILES_SERVICE_COLLABORATION_TOKEN`；`SYNCWAVE_FILES_READ_GRANT_SECRET`=Files 同名；`SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN`=Files worker `SYNCWAVE_COLLABORATION_SERVICE_TOKEN`；Files worker 的 `SYNCWAVE_COLLABORATION_INTERNAL_URL=http://syncwave-s1-collaboration-app:17002`、`SYNCWAVE_FILES_REF_STREAM=SYNCWAVE_FILES_REF_EVENTS`、`SYNCWAVE_FILES_REF_CONSUMER=files-reference-reconciler` 全部 match；`ENV_ALIGNMENT=OK`。
- Reserve：message（`ref_type=message`、`ref_id=message_id`、`scope_id=room_id`、`ref_version=1`、`actor=sender`、`use=content_type`、`use_basis=owner`）、room_avatar（`ref_type=room_avatar`、`ref_id=scope_id=room_id`、`ref_version=expected_profile_version+1`、`use=room_avatar`、`use_basis=owner`）；响应校验 `references` 匹配。
- Grant：`POST /v1/file-grants` 严格 `{"items":[{"file_id","context":{"kind":"message","message_id"}|{"kind":"room_avatar","room_id"}}]}`（未知字段/未知 kind/混合字段→400；≤50）；响应仅 `{"grants":[{"file_id","grant","expires_at"}]}`，拒绝项省略；`sticker_favorite` context 本变更不支持（400）；claims/签名/TTL 与 impl-files 冻结一致；实测真实 Files 接受我们签发的 message/room_avatar grant 读取元数据（tests 与 live smoke）。
- Verify：仅 Files caller token；请求 `{items:[{file_id,ref_type,ref_id,scope_id,ref_version}]}`（message/room_avatar 要求 scope_id decimal），1..50；响应每项 `{file_id,ref_type,ref_id,active,current_version}`：message active=房间 active+消息存在+未撤回+content 规范 file_id 匹配、current_version=messages.version（无行 0）；room_avatar active=房间 active+group+当前 avatar_file_id 匹配、current_version=rooms.profile_version；不返回正文/元数据；`sticker_favorite` 整批 400（im-stickers 后续，已与 impl-files 对齐不会阻塞其拆分批次对账）。
- Outbox：`file.reference.confirmed`/`released` data 严格 `{ref_type,ref_id,scope_id,ref_version,file_ids}`、aggregate=message（confirm v1/release 新 version）或 room（头像，aggregate_id=room_id、aggregate_version=ref_version）；`file.scope.released` data `{scope_type:"room",scope_id}`、aggregate=room、aggregate_version=新 acl_version；envelope 8 字段、schema_version=2；subject 仅 `events.files.file_reference.{confirmed,released,scope.released}`；成员移除/退出/好友删除/拉黑不写 release；群解散不逐消息、不释放 sticker_favorite（由 Files scope 规则保证）。
- 错误：`invalid_content_type` 400、`invalid_content` 400、Files reserve 4xx 统一 409 `file_unavailable`（不泄露存在性）、Files 传输/5xx 503 `dependency_unavailable`、`message_conflict` 409、`profile_version_conflict` 409、`not_group_room` 409、`forbidden`/`not_room_member`/`friendship_required`/`muted` 403、`unauthorized` 401。

## 3. Live 环境变更（lead all-clear 后执行）

1. 对齐检查 → `ENV_ALIGNMENT=OK`（`logs/env-alignment.log`）。
2. 构建 `cargo build -p syncwave-collaboration --bins --locked`（`logs/cargo-build-bins.log`, exit 0）。预检：新 server 临时容器（27002）ready 200；新 outbox 临时容器启动 `outbox_started`（含 Files stream 校验）后删除（`logs/preflight-server.log`, `logs/preflight-outbox.log`）。
3. 应用 `0006_room_avatar.sql` 到 live `syncwave_collaboration`（只 `collaboration-migrate`/migrator 角色）：`logs/apply-0006.log` exit 0；`logs/snapshot-before-0006.log`（版本 1..5，行数 rooms 7201/room_members 35343/messages 47986/outbox 84505，FK 0，表 12）→ `logs/verify-migration-0006.log`（版本 1..6 success，`avatar_file_id bigint YES` 无默认，两 CHECK 定义，FK 0/UUID 0/表 12/avatar 索引 0，现有行 avatar 全 NULL，direct 有 avatar 0，行数前后一致，runtime SELECT/UPDATE= true）。
4. recreate（不是 restart）`syncwave-s1-collaboration-app`（`-p 127.0.0.1:17002:17002 --env-file collaboration.local.env`，目标卷）与 `syncwave-s1-outbox-app`（相同 env/卷），记录旧/新容器与日志：`logs/recreate-services.log`。collaboration `/health/ready` 200（postgres/nats ok）；outbox `outbox_started`；容器 env 键列表包含 4 个新 key（`logs/final-state.log`）。未重启 Identity/Realtime/Files；未触碰其他项目。之后 impl-files 自行重启了 Files-owned 容器，非本 owner 操作。

## 4. 真实测试与结果（全部真实 PG/Redis/Identity/Files/MinIO/NATS，无 mock 业务替身）

命令图例：测试容器使用 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`、网络 `syncwave-s1-20261215_default`、env-file `.env`/`p1-tests.local.env`/`collaboration.local.env`/`collaboration.migrate.local.env`/`files.tests.local.env`；脚本 `scripts/cargo_tool.sh`、`scripts/run_collab_tests.sh`；原始输出在 `logs/`。

| 证据 | 命令/内容 | 结果 | 日志 |
| --- | --- | --- | --- |
| 单元测试 | `cargo test -p syncwave-collaboration --lib --locked`（22 tests：config/content/file_refs/files/outbox/service/sync） | 22 passed, exit 0 | `logs/cargo-test-lib.log`, `logs/all-integration-final.log`（顶部 unit 22） |
| 编译 | `cargo check -p syncwave-collaboration --all-targets --features integration --locked` | exit 0 | `logs/cargo-check.log` |
| 格式/静态 | `cargo fmt -p syncwave-collaboration`；`cargo clippy -p syncwave-collaboration --all-targets --features integration --locked -- -D warnings` | 均 exit 0（fmt/clippy 最终日志） | `logs/cargo-fmt.log`, `logs/cargo-clippy.log` |
| 最终完整套件 | `cargo test -p syncwave-collaboration --features integration --tests --locked -- --test-threads=1` | exit 0：unit 22、contacts 2、files_integration 6、group_management 3、identity_failure 1、migration_contract 4、pin 3、room_message 7、schema_contract 1、sync_v3 2 全绿；outbox_files_e2e ignored（另显式跑） | `logs/all-integration-final.log` |
| Files 集成（live Files/Identity/PG/MinIO） | `files_integration`：`file_message_content_validation_rejects_before_any_write`、`file_message_send_recall_grants_and_lifecycle_are_real`、`room_avatar_set_replace_clear_grants_and_verify_are_real`、`disband_writes_room_scope_release_and_revokes_grant_facts`、`files_unavailable_fails_closed_but_old_ack_text_clear_and_grants_still_work`、`friend_removal_keeps_direct_history_grants_but_blocks_new_file_messages` | 6 passed（最终套件 51.5s）；覆盖四类 content、8192、未知字段、旧 ACK 跳过 Files（Files URL 不可达真实失败）、非 owner/错误 purpose/非位图/不存在统一 409、同键冲突、授予/拒绝、Files 真实接受 grant 读 metadata、撤回 release、移除/重入/退出/好友解除、头像 set/replace/no-op/clear/并发/权限/版本冲突/直聊拒绝、解散 scope、Files 不可用 503 且文本/清空/grant 仍可用、未确认预留核对 | `logs/files-integration.log`（修复前两次失败原因：PNG base64 解码表用错、测试把房间 `name` 当文件元数据；修复后重跑）及 `logs/all-integration-final.log` |
| 迁移契约 | `migration_contract`：live migrator 幂等重复（版本 1..6）、fresh 临时库 0→6（runtime/migrator 角色、6 个迁移、含 0006 约束负向与 runtime 权限）、legacy v2→6 升级保留历史（现有 rooms avatar NULL、direct 拒绝、重复 0006 失败、无 FK/索引）、失败 preflight 回滚 | 4 passed | `logs/all-integration-final.log`, `logs/migration-temp.log` |
| Schema 契约 | `schema_contract`：表清单不变、FK=0、UUID=0、ID 列含 `rooms.avatar_file_id bigint`、头像约束负向（direct/0/负）、runtime 不可 DDL/跨库 | 1 passed | `logs/all-integration-final.log`, `logs/schema-contract.log` |
| 既有回归 | contacts 2、group_management 3、pin 3、room_message 7、sync_v3 2、identity_failure 1 | 全 passed（`group_management` 与 `pin`  disband 断言已按新必需 `file.scope.released` 精确更新并单独断言 payload） | `logs/all-integration-final.log` |
| Outbox→NATS→Files worker E2E | `cargo test ... --test outbox_files_e2e --locked -- --ignored --test-threads=1`（需 live outbox/Files worker，本测试 `#[ignore]`） | 1 passed，9.49s：message 确认→Files `confirmed_at`/`bound_at`、绑定后 owner 无 grant 404、grant 可读；撤回→Files 引用删除；头像 set/replace/clear→旧删新确认/清空删除；解散→`file.scope.released` published 且 Files 同 scope message+room_avatar 引用清零 | `logs/outbox-files-e2e.log` |
| Live HTTP 入口 smoke | `scripts/live_smoke.py` 对 127.0.0.1:17001/17002/17005：注册/登录/好友/建群/上传 PNG/发送 image/旧 ACK/冲突/`POST /v1/file-grants`/Files metadata/无 grant 404/撤回撤销 grant/头像 set+grant+Files metadata+clear | 退出码 0，全部断言通过 | `logs/live-smoke.log` |
| Outbox/worker 启动负向 | 新 outbox 预检含 `SYNCWAVE_FILES_REF_EVENTS` 校验通过；单元测试覆盖文件事件仅映射 Files subject、不映射 collaboration subject、envelope 字段严格 8 个、schema 2、未知类型 None；缺失 stream 分支返回 `outbox_files_stream_unavailable`（单元/代码路径） | 通过（真实缺失 stream 未破坏 live；由 startup 校验代码与预检证明） | `logs/preflight-outbox.log`, `logs/cargo-test-lib.log` |
| 环境/迁移/重建 | 见 §3 | 通过 | `logs/env-alignment.log`, `logs/preflight-*.log`, `logs/apply-0006.log`, `logs/verify-migration-0006.log`, `logs/recreate-services.log`, `logs/final-state.log` |
| SQL/EXPLAIN | `scripts/explain_queries.sql`（Q1–Q10，`EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)`，写语句 rollback） | exit 0；Q1–Q5/Q7/Q10 走 `messages_pkey`/`rooms_pkey`/`room_members_active_user_idx`/`messages_sender_client_unique`/`messages_room_seq_unique`，Execution 0.019–0.303 ms；Q7 目录页无大表 Seq Scan（排序限于该用户 active 房间）；无 ERROR | `logs/explain-files.json`, `SQL-MANIFEST.md` |

修复/重跑说明（均保留原日志）：`all-integration.log`/`all-integration-2.log` 中曾有测试自身问题与旧断言失败（文件消息测试用 URL-safe base64 解码标准 PNG、把房间名纳入禁止字段、测试间并发/全局 outbox 计数、group/pin 解散新增事件断言），均在测试侧修正（非放宽产品断言）；最终 `all-integration-final.log` exit 0 且单独命中 `--ignored` outbox E2E。`cargo-check`/`cargo-test-lib` 早期日志被后续重跑覆盖为最新成功版本。

## 5. 与其它 owner 的接口/剩余事项

- **Web（impl-web）**：live 17002 已是新版本，接口/错误码/字段已通知；Web 的真实 Electron E2E 由 Web owner 执行，不属本报告结果。`/v1/file-grants`、`/v1/files*` 不加入 chat 白名单由 Web 落实。
- **Realtime（impl-realtime-files）**：WS protocol v3/子协议 gate 与 Router 不在本 owner 范围；本侧 `/internal/v1/sync` 仍 v3、无新页段，仅房间摘要新增加性 `avatar_file_id`；内部发送入口共用本侧发送服务（含文件消息 reserve/幂等）。本 owner 未修改/重启 Realtime。
- **Files（impl-files）**：Reserve/Grant/Verify/事件/ACL 契约已对齐并真实互通；`sticker_favorite` 在 im-files 范围外（本侧 verify/grant 均稳定 400，不产生 user aggregate/0007，不影响 Files 拆分批次对账）。Files worker 在其 E2E 时会重启 Files-owned 容器（非本 owner 操作）。
- **独立 Verification（任务组 7）**：未执行；本报告仅实现者自测。以下属 Verification/后续：代表性 100k Files/大规模种子下的全量 SQL `EXPLAIN`/P99/并发 1/5/10 档 ≥1000 样本、真实 NATS 流/Router/ACL 负向与双向隔离、Files/Worker/NATS/PG 故障重启轮次、Electron 打包 E2E、收藏边界最终确认、独立 `passed/failed/blocked` 结论。
- **范围边界**：`sticker_favorite` 收藏表/API/UI/sync v4/verify favorite/grant context/user aggregate 属后续 `im-stickers`（lead 已另行授权下一步）；本变更未创建收藏表、未改 outbox CHECK、未新增 `/sync` 页段。
- **配置债务**：Collaboration server/outbox 现强依赖 4 个 Files env（与 Files 值匹配），旧 env 会启动失败（预期 fail-visible）；轮换 `SYNCWAVE_FILES_READ_GRANT_SECRET`/服务 token 需双密钥或协调切换，未在本轮实现。
- **数据痕迹**：真实测试在 live DB 创建了用户/房间/消息/outbox 数据（既有测试惯例）并在 Files DB 产生测试上传/预留/引用；未清理用户数据；未确认预留由 Files worker 对账/GC 处理（horizon 默认 1h）；
- **未提交**：所有改�动未 commit/push/archive；OpenSpec tasks 未修改/未勾选。

## 6. 证据目录

`docs/engineering/evidence/wechat-im-parity/im-files/collaboration/20261217-apply/`：
- `REPORT.md`（本文件）、`SQL-MANIFEST.md`
- `scripts/`：`cargo_tool.sh`、`run_collab_tests.sh`、`check_env_alignment.sh`、`preflight_server.sh`、`preflight_outbox.sh`、`recreate_services.sh`、`apply_0006.sh`、`run_snapshot_sql.sh`、`snapshot_before_0006.sql`、`verify_migration_0006.sql`、`explain_queries.sql`、`run_explain.sh`、`live_smoke.py`、`gen_png_fixture.py`、`inspect_containers.sh`、`collect_final_state.sh`
- `logs/`：`env-alignment.log`、`cargo-check.log`、`cargo-test-lib.log`、`cargo-build-bins.log`、`cargo-fmt.log`、`cargo-clippy.log`、`preflight-server.log`、`preflight-outbox.log`、`snapshot-before-0006.log`、`apply-0006.log`、`verify-migration-0006.log`、`recreate-services.log`、`files-integration.log`、`all-integration*.log`、`remaining-integration.log`、`pin-rerun.log`、`outbox-files-e2e.log`、`live-smoke.log`、`explain-files.json`、`final-state.log`、`migration-temp.log`、`schema-contract.log`
- 文件 sha256 列表见 `logs/final-state.log`（revision/工作区指纹非秘密证据）。
