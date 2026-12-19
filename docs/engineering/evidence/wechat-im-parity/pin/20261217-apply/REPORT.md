# im-conversation-pin — Collaboration 后端 Apply 证据

日期：2026-12-17；执行：impl-collaboration；分支/基线：`refactor` @ `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（未提交）。

范围：仅本切片 Collaboration 后端与迁移；不改 G2 的 0001–0004、不改 G2 设计、不改 Web 测试、不改根夹具、不改 OpenSpec/tasks/其他 docs；未开始 Files/stickers；未做 git 提交/推送/归档。

## 1. 变更

- `syncwave-rust/services/collaboration/migrations/0005_conversation_pin.sql`：在 `room_members` 增加 `pinned boolean NOT NULL DEFAULT false`、`preferences_version bigint NOT NULL DEFAULT 1` 与 CHECK `preferences_version >= 1`；无新表、无 FK、无 UUID、无新索引；不改既有迁移。
- `services/collaboration/src/service.rs`：`ROOM_SUMMARY_SELECT`、`RoomSummaryRow`、`MembershipView` 增加 `pinned/preferences_version`；`new_room_detail` 新成员默认 `false/1`；新增 `PinRoomInput`、`PinRoomResponse`、`set_room_pin`。
  - `set_room_pin`：同事务内先 `ensure_active_member`（active 房间 + active 成员），再单条条件 UPDATE（`preferences_version + CASE WHEN pinned IS DISTINCT FROM $1 THEN 1 ELSE 0 END`），不锁房间行；并发移出/解散时 UPDATE 0 行返回 `not_room_member`；不写 Outbox/control/room_events、不改 `acl_version/profile_version/last_seq/last_activity_at`。
  - 目标态幂等：同值不递增；真实变化版本单调 +1；重入/new epoch 新行默认 `false/1`。
- `services/collaboration/src/http.rs`：新增 `PUT /v1/rooms/{room_id}/pin`（Bearer 认证、统一错误 envelope、`{pinned:boolean}` body、`deny_unknown_fields`）。
- 响应契约（已与 Web 对齐）：top-level `{room_id, membership_epoch, pinned, preferences_version}`；`room_id` 为十进制字符串；`/v1/sync`、房间 summary/detail 的当前用户 `membership` 包含 `pinned`（boolean）与 `preferences_version`（number）；sync/room token 仍为 v3，不新增 WS 帧。
- 测试：更新 `migration_contract.rs`（迁移计数 1–5、fresh 五迁移、升级 0005 默认值 + CHECK、列 runtime UPDATE 权限）、`schema_contract.rs`（默认值、pin 更新、CHECK 负向、reentry 历史行）、`sync_v3_integration.rs`（membership 现返回 pin 字段默认值）；新增 `pin_integration.rs` 并加入 `Cargo.toml`。

## 2. 迁移（真实 PostgreSQL）

- 命令：`scripts/apply_migration.sh`（真实 `collaboration-migrate` + migrator 角色，连接项目 `syncwave_collaboration`），exit 0；日志 `logs/migrate.log`。
- 命令：`scripts/verify_migration.sh`，exit 0；日志 `logs/migration-verify.txt`（14:04:53）。关键输出：
  - `_sqlx_migrations`：1–5 全部 success=true；`5|conversation pin|t`。
  - `room_members.pinned boolean NOT NULL DEFAULT false`；`preferences_version bigint NOT NULL DEFAULT 1`。
  - CHECK `room_members_preferences_version_positive` = `CHECK ((preferences_version >= 1))`。
  - FK=0；业务表=12；UUID 列=0。
  - 迁移完成时既有成员行 34,034 行全部为默认值（pinned 行 0、非默认版本 0），未改写 G2 现有数据。
  - runtime 对 `room_members.pinned/preferences_version` 的 UPDATE 列权限均为 true（表级授权自动覆盖新列）。
- 迁移契约测试（真实临时库）：`migration_contract.rs` 4/4 通过；fresh 五迁移 + repeat no-op + runtime DDL 拒绝、legacy v2 升级 0003/0004/0005 且旧数据不变；日志 `logs/pin-targeted-tests.log`、`logs/pin-collaboration-tests.log`。

## 3. 编译/静态检查与测试

- `cargo fmt --all` + `cargo check -p syncwave-collaboration --all-targets --features integration --locked`：exit 0（`logs/cargo-check.log`）。
- `cargo build -p syncwave-collaboration --bins --locked`：exit 0（`logs/cargo-build.log`，14:04:40）。
- `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --features integration --locked -- -D warnings`：exit 0（`logs/pin-fmt-clippy.log`，14:09:58）。
- `cargo test -p syncwave-collaboration --features integration --tests --locked -- --test-threads=1`：exit 0，**33 passed / 0 failed**（10 lib + 23 integration；其中 `pin_integration` 3/3、`migration_contract` 4/4、`schema_contract` 1/1、`sync_v3_integration` 2/2、contacts 2、group 3、identity_failure 1、room_message 7）；`logs/pin-collaboration-tests.log`（14:09:45）。
- `cargo test --workspace --locked`：exit 0，**72 passed / 0 failed**；`logs/pin-workspace-tests.log`（14:10:18）。
- 未修改 Web 测试或根夹具；`cargo_pin_*` 脚本仅新增在 pin 证据目录。

### pin_integration.rs 覆盖

1. `pin_target_state_versions_membership_fields_and_no_side_effects_are_real`：direct/group active 成员置顶；首次 1→2；同值 no-op 版本不变；取消 2→3；响应精确 4 字段；detail/房间列表/sync v3 membership；owner 不受影响；缺失/未知字段/类型/无效 path 400、不存在 404、非成员 403；真实 PG 对比 rooms 字段、outbox/control/room_events/messages/active member 数量全部不变。
2. `pin_removed_disbanded_and_reentry_reset_are_real`：置顶后被移除 pin 403；非成员 403；重新加入新 epoch 2 默认 false/1（detail+sync）；新 epoch 再 pin 版本 2；解散后 owner/member/outsider 均 pin 403，active 成员 0，历史行保留但不参与 active 查询；解散后 sync 不可见/不复活。
3. `pin_concurrency_and_membership_races_are_safe`：10 并发相同目标全部 200 且版本只到 2；20 并发混合 true/false 全部 200，最终状态等于最高版本响应，版本只在真实变化时递增；pin 与移除竞争、pin 与解散竞争：移除/解散必定提交，pin 返回 200（先提交）或 403 `not_room_member`（fail-closed），无半写；竞争场景事件计数证明 pin 不产生 Outbox/control（remove 仅 +1/+1，disband 仅 +1/+2）。

## 4. 真实容器 live 验证

- 项目容器在 14:00 左右启动；仅执行一次 `docker restart syncwave-s1-collaboration-app`（脚本 `scripts/restart_collaboration.sh`，14:10 左右）使新二进制生效；未重启/停止其他服务、未触碰其他项目。
- 健康：`http://127.0.0.1:17001/health/ready`、`17002`、`17003`、`17004` 均 **200**，Collaboration status=ok。
- `scripts/pin_smoke.mjs`（真实 HTTP，`node --env-file=syncwave-rust/collaboration.local.env`）：exit 0，日志 `logs/pin-smoke.log`（14:10:54）。关键真实输出：
  - `PUT /v1/rooms/650885943607181312/pin`（B，group）→ `{"room_id":"650885943607181312","membership_epoch":1,"pinned":true,"preferences_version":2}`。
  - 同目标重复 → `preferences_version: 2`（no-op）；detail/sync v3 成员字段均 `pinned=true, preferences_version=2`；owner A membership 默认 `false/1`；取消后版本 3，重复取消仍 3。
  - 另对 direct room `650885943623958528` 置顶成功（version 2）；group 与 direct 均可用。
- 注意：smoke 与集成测试会在真实库留下用户/房间/成员/pin 测试数据；未删除或伪造任何数据，未改变既有 G2 数据语义。

### 4.1 SQL EXPLAIN（pin 点更新与受影响房间摘要）

- 脚本：`scripts/explain_pin.sql`、`scripts/explain_pin.sh`；原始 JSON：`logs/explain-pin-raw.txt`；解析：`logs/explain-summary.json`、`logs/explain-summary.md`。
- `S51_pin_point_update_rollback`（真实事务内执行点 UPDATE 后 `ROLLBACK`，不持久化更改）：root `ModifyTable`，**0.410ms**，Actual Rows 1，命中 `room_members_active_user_idx`，无 Seq Scan。与 `set_room_pin` 的条件 UPDATE 形状一致。
- `S52_room_summary_with_pin_fields`（G2 性能 owner 650876832538697728，3,002 个活跃房间，带 `rm.pinned/preferences_version` 的 ROOM_SUMMARY_SELECT，LIMIT 51）：root `Limit`，Actual Rows 51，无 Seq Scan；使用 `rooms_activity_idx`、`room_members_active_pair`、`messages_room_seq_unique`。**该次执行 33.445ms**（Planning 4.150ms；room_activity_idx 扫描 3,310 个近期房间后找到 52 个 owner 匹配；9,846 shared hits / 220 shared reads），发生在 06:15Z Docker/WSL 重启后冷缓存且测试数据分散的窗口；G2 follow-up 对同一 SQL/同一 owner 的暖缓存 EXPLAIN 为 0.778ms（`../g2/collaboration/followup-20261216/REPORT.md`）。pin 仅在同表加两列，不改变访问路径；此 33ms 不作为 pin 达标结论，最终验收应在干净/暖缓存窗口重跑受影响 SQL 的 EXPLAIN 与 P99。

## 5. 环境与协作

- 本轮开始时项目 9 个容器均 Exited（29 分钟）；由 `scripts/start_services.sh` 启动项目自有 9 个容器；之后只重启 Collaboration 一次。迁移/测试/构建均连接真实项目 PostgreSQL/Identity/Redis/NATS 容器。
- **06:15Z 环境事件**：WSL/Docker 发生重启，9 个 `syncwave-s1-*` 容器全部 Exited(255)；lead 已确认是环境重启而非 pin 代码/迁移问题。14:16:4x 左右我们仅对项目自有 9 个容器执行启动（`scripts/start_services.sh`），14:16:56 本地检查 17001/17002/17003/17004 `/health/ready` 全部 200；迁移 0005 与协作数据持久化保留；没有在 Web E2E 开始后主动重启/停止服务。后续 Web 继续做最终 health/ E2E 检查。
- **06:17:41Z 第二次环境事件**：Docker 守护进程再次重启（`dockerd` 启动约 06:17:51Z），9 个 `syncwave-s1-*` 容器以 exit 0 优雅退出；其他 Compose 项目因 restart policy 被自动拉起，而本项目容器 `restart=no`。不是 impl-collaboration 或 impl-web E2E harness 停止的（Web 当时尚未启动 E2E，只做 curl 健康检查/静态测试/打包）。本报告完成时服务处于该守护进程重启后的 down 状态，后续由 impl-web/lead 在 Docker 稳定后启动并完成 pin E2E；我未再次重启，也未在 Web E2E 窗口跑重负载。第二轮重启前已验证迁移 0005 保留；第二轮后的最终健康/迁移状态由 Web/lead 启动后确认。
- 运行时真实 Agent 环境（WSL/Windows 共享主机）存在其他项目/代理负载；本轮 pin 功能/接口测试全部通过，但未在 Web E2E 窗口内制造额外高并发负载。
- impl-web 于 14:12 左右通知开始 pin 真实 Electron E2E + G2 回归；已回复：不再重启/停止服务、不跑重负载。
- **Web E2E/受影响 G2 回归完成（impl-web 报告，2026-12-17 14:37Z）**：服务由 lead 于 14:19:35 拉起后，pin E2E **3/3 通过**（pin/unpin/排序/草稿/未读/跨设备/重入/失败/旧 sync 延迟）；受影响 G2 回归 **23/23 文件最终通过**（含 pin 复跑；auth.e2e 在 Identity 重建后 2/2；electron.e2e 首次偶发对比度失败后 4 次隔离重跑通过；无 skipped）。最终 17001–17004 health=200，identity/collaboration/realtime-b 容器 running；仅测试自身重启 Collaboration/RealtimeB/Identity 并恢复，未改 env/restart policy。证据：`../web/20261217-apply/REPORT.md`。

## 6. 剩余项（不属于本轮 Collaboration 后端实现，或按 lead 优先级延期）

- **未做**：pin API 1/5/10×1000 P99 采样（以及干净窗口下受影响读取的最终 EXPLAIN 复测；pin 点更新 EXPLAIN 已完成，见 §4.1）。原因：lead 冻结 G2 P99 诊断并以 pin 交付优先；Web E2E 运行期间不跑重负载/重启服务。应在 Web E2E 结束后由最终集成/验收补跑并记录未达标/达标，不把本轮测试宣称为 pin 性能验收。
- **未做**：最终独立验收；未提交/推送/归档。
- **仍开放**：G2 follow-up 的 4 项核心 P99>50ms（messages.send@5、invite hot-room@5/@10、rooms.list@10）未达标，功能回归通过不改变性能失败；见 `../g2/collaboration/followup-20261216/REPORT.md`，待最终集成性能复验。
- G2 follow-up 报告已补全并保留 4 项核心 P99>50ms 未达标（`../g2/collaboration/followup-20261216/REPORT.md`），按 lead 指示留最终集成性能复验；不得将 G2 性能表述为全部通过。

## 7. 文件/脚本索引

- 实现：`syncwave-rust/services/collaboration/migrations/0005_conversation_pin.sql`、`src/service.rs`、`src/http.rs`、`tests/pin_integration.rs`、`tests/migration_contract.rs`、`tests/schema_contract.rs`、`tests/sync_v3_integration.rs`、`Cargo.toml`
- 脚本：`scripts/{start_services.sh,restart_collaboration.sh,apply_migration.sh,verify_migration.sh,verify_migration.sql,explain_pin.sh,explain_pin.sql,cargo_pin_check.sh,cargo_pin_targeted.sh,cargo_pin_tests.sh,cargo_pin_build.sh,cargo_pin_clippy.sh,cargo_pin_workspace_tests.sh,pin_smoke.mjs}`
- 日志：`logs/{cargo-check.log,cargo-build.log,migrate.log,migration-verify.txt,pin-targeted-tests.log,pin-collaboration-tests.log,pin-fmt-clippy.log,pin-workspace-tests.log,pin-smoke.log,explain-pin-raw.txt,explain-summary.json,explain-summary.md}`
- `scripts/start_services.sh` 仅执行 `docker start`，**不会设置/修改 restart policy**；当前项目容器 `restart=no` 继承自既有 Compose/容器配置，本轮未修改 restart policy，也未修改 Compose 文件。
