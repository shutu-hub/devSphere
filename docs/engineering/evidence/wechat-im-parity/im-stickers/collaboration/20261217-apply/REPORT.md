# im-stickers Collaboration 实现与 live v4 cutover 报告

- Owner：`impl-collaboration-files`（现为 im-stickers Collaboration owner，lead 授权）
- 时间（UTC）：2026-12-17T07:20–07:35 左右（离线/临时库阶段）
- 分支：`refactor`，HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；全部改动未提交。
- 当前状态：**lead 于 2026-12-17T08:24Z 给出 v4 窗口 GO 后已执行 live cutover**：0007 已应用（版本 1..7）；collaboration/outbox 已 recreate 为 v4 新代码（health 200 / outbox_started）；live smoke、核心/契约/EXPLAIN 测试、impl-files `full_favorite_e2e.py` 31/31 及全部剩余 live 回归（files_integration 6/6、group 3/3、identity_failure 1/1、pin 3/3、room_message 7/7；contacts 2/2 更早通过）在 Web all-clear 后完成并全绿；fmt/clippy(final) exit 0。本报告仅实现者自测，独立 Verification（任务组 6/7）未执行，不宣称整体 passed。
- 范围：只改 `syncwave-rust/services/collaboration/**` 与 `docs/engineering/evidence/wechat-im-parity/im-stickers/collaboration/**`；未修改 `0001`–`0006`、G2/pin/im-files artifacts、Files/Web/Realtime/platform/shared env/其他 docs；未提交/推送/归档；未打印秘密。

## 1. 改动文件（Collaboration）

- 新增 `migrations/0007_sticker_favorites.sql`：`CREATE SEQUENCE user_sticker_favorite_version_seq AS bigint`；`CREATE TABLE user_sticker_favorites(user_id,file_id,favorite_version,saved_at,removed_at)` 复合主键 `(user_id,file_id)`、`user_sticker_favorites_version_positive`、`user_sticker_favorites_removed_shape`；`outbox_events` 旧 `outbox_aggregate_type` 移除后重建为 `room|message|user`，新增 `outbox_user_aggregate_file_events`（user 仅允许 `file.reference.confirmed`/`file.reference.released`）；表 runtime DML + sequence USAGE/SELECT 授权；无 FK/UUID/触发器/元数据/反向索引；未改 0001–0006。
- 新增 `src/stickers.rs`：收藏添加/取消实现（见 §2）、版本 sequence、墓碑、目标态幂等、来源消息可见性、并发条件写入、user-aggregate Outbox；`FavoriteVerifyRow`/`load_favorite_verify_rows`、`active_favorite_file_ids`、`active_favorite_exists`/`active_favorite_in_tx`；严格请求单元测试。
- `src/config.rs`：无新增 env（im-stickers 不需要新配置）。
- `src/files.rs`：`reserve_message` 增加 `use_basis` 参数（image/file 仍 `owner`；sticker 可 `favorite|owner`）；新增 `reserve_sticker_favorite(user_id,file_id,ref_version,use_basis)`（`ref_type=sticker_favorite`、`ref_id=user_id`、`scope_id=None`、`use=favorite`、`use_basis=owner|source_visible`）。
- `src/service.rs`：消息发送对 `content_type="sticker"` 在事务外查询当前活跃收藏选择 `use_basis="favorite"`（否则 `owner`），调用 Files reserve；本地事务内若 basis=`favorite` 复验 `(sender,file_id)` 活跃收藏仍存在，否则 `file_unavailable` 失败且不回退；`image`/`file` 仍 owner-only；其余发送/撤回/头像/Outbox 行为不变。`add_outbox_event`/`file_reference_payload` 提为 `pub(crate)` 供 stickers 复用。
- `src/file_refs.rs`：`POST /v1/file-grants` 支持 `context.kind="sticker_favorite"`（仅当前用户活跃行 `removed_at IS NULL`，独立于来源房间/消息/好友，purpose=`sticker_favorite`，TTL 30s，拒绝项省略，不调 Files）；`/internal/v1/file-references/verify` 的 `scope_id` 改为 `Option` 并接受 null/省略（仅对 `sticker_favorite`；message/room_avatar 仍必须带 scope_id），新增 validate helper、favorite 批量查询与 active/current_version 规则（active=行存在且 `removed_at IS NULL` 且 `favorite_version==ref_version`；current_version=当前版本，无行 0）。
- `src/http.rs`：`POST /v1/stickers/favorites`、`DELETE /v1/stickers/favorites/{file_id}` 外部路由/处理器（无 GET 列表，GET 走 405 method_not_allowed）；`AppState::from_pool` 抽出供测试装配。
- `src/error.rs`/`src/service.rs`：新增 `sticker_favorite_source_not_visible` 403（`sticker_favorite_source_not_visible`）、`sticker_favorite_version_conflict` 409，映射到 `ServiceError`。
- `src/sync.rs`：共享 codec `v3→v4`（sync 与 room after_change；`TOKEN_PREFIX="v4"`、`TOKEN_VERSION=4`）；`SyncTokenData`/payload 新增 `sticker_favorites_after`/`sticker_favorites_done`；`SyncResponse` 新增必填 `sticker_favorites:{items:[{file_id,saved_at}],has_more}`（仅 `removed_at IS NULL`、`file_id` keyset、limit+1、同一只读快照、按 `file_id ASC`）；同步完成判据包含收藏页；旧 v3/更早 token `UnsupportedVersion` → reset_required；单元测试更新到 v4/新字段/旧版本 reset。
- `src/lib.rs`：注册 `stickers`；新增 `#[doc(hidden)] build_router_with_pool(pool, id_generator)`（临时库联调；跳过平台库名校验，路由/业务不变），保留现有 hidden builders。
- `README.md`：补充 im-stickers 收藏 API/版本/墓碑/Outbox、发送资格、grant context、verify favorite、sync v4、测试说明。
- 测试：新增 `tests/stickers_integration.rs`（4 个真实测试）、`tests/favorites_outbox_e2e.rs`（1 个 `#[ignore]` live E2E：收藏 user Outbox->NATS->Files worker 确认/取消/重加/来源撤回/解散 scope 保留收藏，窗口后显式运行）；`tests/sync_v3_integration.rs` 更新到 v4/`sticker_favorites` 页与旧 v3 token reset，并改用 pool 装配以便临时库运行；`tests/migration_contract.rs` 覆盖 0007 fresh/升级/重复/约束/权限/outbox user CHECK/legacy 0006→0007；`tests/schema_contract.rs` 覆盖 13 表/收藏列/PK/约束/outbox user 约束/runtime 隔离，库名断言改为从 URL 推导（支持临时库）；`tests/pin_integration.rs` sync token 前缀断言 v3→v4；`tests/files_integration.rs` 原 verify `sticker_favorite` 拒绝用例改为真正未知类型（favorite 支持后由 stickers_integration 覆盖）。
- 证据目录：新增 `scripts/cargo_tool.sh`、`run_stickers_temp_tests.sh`、`cargo_isolated_check.sh`、`run_stickers_live_tests.sh`、`apply_0007.sh`、`recreate_services.sh`、`verify_migration_0007.sql`、`run_snapshot_sql.sh`、`explain_queries.sql`、`run_explain.sh`、`live_smoke_stickers.py`、`CUTOVER-SEQUENCE.md`、本报告；日志见 §4。

## 2. 实现的冻结契约

- 收藏表/版本：`favorite_version` 仅来自 sequence 的 `nextval`，添加/重新激活/取消均先取版本；添加条件 upsert `favorite_version < incoming`，取消条件 update `removed_at IS NULL AND favorite_version < incoming`；取消保留原 `saved_at` 与墓碑行；重加清除 `removed_at`、更新 `saved_at` 与更高版本；无版本/墓碑出现在 HTTP 响应或 sync 中；不自动清理墓碑；不设收藏上限/限流。
- 添加 API：严格 `{file_id, source_message_id?}`（未知字段/数字 ID/非法 JSON → 400 `invalid_request`；未认证 401）；已活跃直接 200 当前 `{file_id,saved_at}`（不重验来源/不调 Files/不写事件）；非活跃→活跃：来源校验（active 房间、请求者 active 成员、`room_seq > join_seq`、未撤回、`content_type='sticker'`、规范 content file_id 一致；不满足统一 403 `sticker_favorite_source_not_visible`）或 owner 路径；Files reserve（`sticker_favorite`/`user_id`/`scope_id=NULL`/`ref_version`/`use=favorite`/`use_basis=owner|source_visible`）；Files 4xx 统一 409 `file_unavailable`、传输/5xx 503 `dependency_unavailable`；本地事务条件 upsert + 同事务 user `file.reference.confirmed`（`aggregate_type='user'`、`aggregate_id=user_id`、`aggregate_version=favorite_version`、payload `{ref_type:"sticker_favorite",ref_id,ref_version,file_ids}`，无 scope_id/元数据）；200 `{file_id,saved_at}`；失败/冲突零行零事件；并发目标已达成返回当前成功，否则 409 `sticker_favorite_version_conflict`。
- 取消 API：活跃→墓碑+更高版本+同事务 user `file.reference.released`→204；已取消/不存在 204 无版本/事件；不调用 Files；不删消息/文件/其他用户收藏；并发已取消 204、更高活跃版本 409。
- 发送资格：`sticker` 发送资格=owner 或当前活跃收藏；事务外选择 basis、预生成 message_id、Files reserve message ref；事务内 `favorite` basis 复验失败返回 `file_unavailable`（不回退/不写部分状态）；`image`/`file` 保持 owner-only；消息 content/指纹/幂等/撤回/历史/sync/WS v3 不变。
- 读 grant：`context.kind="sticker_favorite"` 仅当前用户活跃收藏（省略拒绝项、不泄露存在性/元数据、不调 Files），claims purpose=`sticker_favorite`、TTL 30s、签名与 im-files 一致。
- verify：Files caller 专用；`message`/`room_avatar` 仍必须 `scope_id`；`sticker_favorite` 必须 `scope_id` null/省略；favorite active/current_version 规则如上；每项必回最小 5 字段；不返回正文/元数据。
- sync v4：旧 v3/更早 sync 与 room `after_change` token reset（`reset_required` scope sync/room）；响应新旧页段字段齐全；收藏页仅活跃行、file_id 升序 keyset、limit+1、同一只读快照；WS v3 无收藏帧；无 GET 收藏列表/第二同步。
- Outbox：收藏 confirm/release 复用 `events.files.file_reference.confirmed/released` → 独立 Files stream（不进入 events.collaboration.>）；envelope 仍严格 8 字段/schema 2；user aggregate 仅允许这两类事件（DB CHECK）；`file.scope.released` 仍只释放 message/room_avatar（Files 侧保留 favorite，本侧不产生 scope 清理收藏）。

## 3. 真实测试（临时 PostgreSQL 库 + 真实 Identity/Files/MinIO，未触碰 live DB）

命令：`scripts/run_stickers_temp_tests.sh <log> cargo test ...` 创建唯一临时库（fixture admin 角色），通过 `SYNCWAVE_TEST_COLLABORATION_*`/`SYNCWAVE_POSTGRES_URL` 覆盖指向临时库；phase1 运行 `migration_contract`（真实 sqlx migrator 在临时库执行 0001→0007），phase2 运行目标测试；结束后 DROP 临时库；live `syncwave_collaboration` 未被迁移/写入；测试使用真实 Identity（注册/登录）与真实 Files 服务（上传/元数据/引用 DB 核对）。日志中临时库名与退出码可见，凭证/URL 不打印。

| 证据 | 结果 | 日志 |
| --- | --- | --- |
| `cargo fmt -p syncwave-collaboration` / `cargo clippy -p syncwave-collaboration --all-targets --features integration --locked -- -D warnings` | 最终均 exit 0 | `logs/fmt-6.log`, `logs/clippy-3.log`（更早 lint 修复见 clippy-1/2） |
| `cargo check -p syncwave-collaboration --all-targets --features integration --locked` | exit 0 | `logs/check-3.log` |
| `cargo test -p syncwave-collaboration --lib --locked` | exit 0（23 unit tests：含 stickers 严格请求、sync v4 token/tamper/旧版本 reset、file_refs grant/verify 新契约） | `logs/unit-1.log` |
| 临时库 `migration_contract`（phase1，每次实际运行） | 4 passed：live-style migrator 重复（临时库版本 1..7）、fresh 0→7（runtime/migrator 权限、约束负向、0007 sequence/outbox user CHECK、失败 preflight 回滚）、legacy v2→7 保留历史、重复 0007 失败 | `logs/temp-tests-6.log`（phase1）等 |
| 临时库 `schema_contract` | 1 passed：13 表清单、ID 列含 user_sticker_favorites、FK0/UUID0、收藏 PK/CHECK 负向（版本 0、removed_at<saved_at、重复 PK）、outbox user 仅文件事件、runtime 不可 DDL/跨库 | `logs/temp-tests-6.log` |
| 临时库 `stickers_integration` | 4 passed（真实 Identity/Files/PG，~42s）：见下 | `logs/temp-tests-6.log`, `logs/temp-tests-5.log` |
| 临时库 `sync_v3_integration`（已更新 v4） | 2 passed：v4 token、`sticker_favorites` 页存在、旧 v3/v2/v1 sync 与 room token reset、分页/联系人等回归 | `logs/temp-tests-5.log` |
| 既有测试编译 | `cargo check --all-targets --features integration` exit 0（含 pin/group/contacts/room_message/files/outbox 测试） | `logs/check-3.log` |
| 隔离目标目录全测试编译（未触碰共享 target 卷） | `scripts/cargo_isolated_check.sh`：`CARGO_TARGET_DIR=/tmp/target cargo check -p syncwave-collaboration --all-targets --features integration --locked`（含新增 `favorites_outbox_e2e.rs` 与 pin 的 v4 断言） | exit 0 | `logs/isolated-check-1.log` |

`stickers_integration` 覆盖（4 个测试）：
1. `favorites_source_versions_tombstones_grants_and_verify_are_real`：可见 sticker 来源收藏成功（响应仅 `file_id/saved_at`，无版本/墓碑/元数据）、DB 行/版本/saved_at、user Outbox payload 精确与 schema2、无消息/房间/控制/计数器副作用、Files `sticker_favorite` ref `scope_id NULL`/版本一致；活跃幂等（同 saved_at、无新事件/新版本）；image 来源 403、非成员来源 403、file_id 不匹配 403、不存在来源 403、owner 路径非 owner 409 `file_unavailable`、错误 purpose 409、严格 body/未认证 401、GET 列表 405；owner 无来源收藏成功；grant sticker_favorite（claims purpose、TTL30、Files metadata 真实读取成功）、非活跃用户省略、混合请求省略、50/51 边界；verify favorite（active、stale 版本 inactive、无行 0、scope_id 必填规则、message/room 缺 scope 400）；取消墓碑（更高版本、保留 saved_at、removed_at、user release Outbox 精确、幂等取消、取消后新 grant 省略、Files 旧 grant TTL 内仍可读、verify inactive/current_version）；重新收藏（更高版本、清墓碑、更新 saved_at、Outbox confirmed、grant 恢复、verify active/旧版本 inactive）；来源 recall 不删收藏且仍可 grant、recall 来源拒绝新收藏；自退群/重入后隐藏旧来源拒绝新收藏；群解散不删收藏且 grant 保留。
2. `sticker_send_qualification_owner_or_active_favorite_is_real`：非 owner A 通过活跃收藏发送 sticker 成功（message content 规范、Files `message` ref 存在、message confirm Outbox 精确）；取消收藏后同键重放返回原 ACK（跳过 Files）、新键 409 `file_unavailable` 且无消息/序号/Outbox；image 非 owner 409；owner 无收藏仍可 owner basis 发送；收藏发送与取消并发（结果仅 200 或 409，200 时消息存在、409 时无消息，最终墓碑与 release 版本一致；消息 ref 与收藏 ref 独立）。
3. `sync_v4_favorite_page_tokens_reset_and_keyset_are_real`：active 收藏 3 个（取消 1 个）后按 limit=1 分页完整枚举：token 均 `v4.`、所有页段存在、仅活跃行、file_id 升序、项仅 2 字段、无墓碑/版本/元数据；完整 token 启动新轮次；旧 v3/v2/v1 sync token → 409 `reset_required` scope `sync`；房间 history change token `v4.`、旧 v3 room token → 409 scope `room`。
4. `concurrent_favorite_add_remove_keeps_highest_version_and_consistent_outbox`：6 轮每轮 4 并发 add/remove：仅 200/204/409(`sticker_favorite_version_conflict`)；行唯一、Outbox 版本严格递增、最后事件类型/版本/file_ids 与当前行状态完全一致。

真实 Files 交互已验证（临时库测试）：Files 接受 `sticker_favorite` reserve（owner/source_visible）、`message+use=sticker+use_basis=favorite` reserve，并创建对应 `file_references`（scope_id NULL/room 与 ref_version 一致）；Files 真实 metadata 读取接受 Collaboration 签发的 `sticker_favorite` grant。Files worker live 对账/确认/释放与 Outbox→NATS→Files 的 favorite 事件链路因需 live 0007/cutover，尚未执行（窗口后由本 owner+impl-files 执行）。

## 3.1 Live v4 cutover 结果（lead GO 后执行）

命令/日志均在 `logs/`；未打印任何秘密；未重启 Identity/Realtime/Files/NATS，未触碰其他项目资源。

| 步骤 | 结果 | 日志 |
| --- | --- | --- |
| 切前状态检查 | HEAD `ea69b4ca…`、分支 `refactor`、项目容器齐全 | `logs/pre-cutover-state.log` |
| 最终 bins 构建 | `cargo build -p syncwave-collaboration --bins --locked` exit 0（含 0007/v4 最终源码） | `logs/build-final.log` |
| 切前快照 | 版本 1..6；`user_sticker_favorites` 不存在；rooms 7495 / room_members 53511 / messages 61052 / outbox 128259；FK 0；业务表 12 | `logs/snapshot-before-0007.log` |
| 应用 0007（仅 migrator 角色） | exit 0 | `logs/apply-0007.log` |
| 迁移校验 | 版本 1..7 success；5 列（user_id/file_id/favorite_version bigint NOT NULL、saved_at timestamptz NOT NULL default now()、removed_at nullable）；`user_sticker_favorites_pkey`、version_positive、removed_shape；`outbox_aggregate_type` 含 user；`outbox_user_aggregate_file_events`；FK 0；业务表 13；UUID 0；runtime SELECT/INSERT/UPDATE/DELETE + sequence USAGE/SELECT 全 true；favorites 行 0；rooms/messages/outbox 与切前一致 | `logs/verify-migration-0007.log` |
| recreate（非 restart）collaboration+outbox | 新容器 Up；collaboration `/health/ready` 200（postgres/nats ok）`http_started`；outbox `outbox_started`（含 Files stream 校验）；环境沿用既有 env 文件；仅此两容器重建 | `logs/recreate-services.log` |
| Live HTTP smoke | `live_smoke_stickers.py` exit 0：收藏添加响应仅 `{file_id,saved_at}`；sync v4 token 前缀 + `sticker_favorites` 页；旧 v3 sync/room token 409 `reset_required`；`sticker_favorite` grant 被真实 Files metadata 接受（非 owner A 读 B 的文件）；非 owner 收藏发送成功；取消后新 grant 省略、Files 旧 grant TTL 内仍可读、新发送 409 `file_unavailable`、同键旧 ACK 返回；GET 收藏列表 405 | `logs/live-smoke-stickers.log` |
| Live 核心/契约测试 | `migration_contract` 4 passed（含 live migrator 重复与临时库 fresh/legacy/rollback）、`schema_contract` 1 passed、`stickers_integration` 4 passed、`sync_v3_integration` 2 passed（v4） | `logs/live-stickers-core.log` |
| Live Outbox→Files worker E2E | `favorites_outbox_e2e` 1 passed（8.37s：user confirmed published→Files `sticker_favorite` ref confirmed+scope NULL；取消→released published→Files ref 删除；重加更高版本确认；来源消息撤回不删除收藏 ref；群解散 scope release 清 message/room_avatar 但保留收藏 ref）；`outbox_files_e2e` 1 passed（9.24s） | `logs/live-outbox-e2e.log` |
| Live 回归（部分） | `contacts_integration` 2 passed；`files_integration` 前 3 个测试及第 4 个运行中被 impl-web Electron v4 E2E 的 no-live-write 请求主动暂停（作业终止）；剩余 `files_integration` 4 个 + `pin_integration`/`group_management_integration`/`room_message_integration`/`identity_failure_integration` 待 Web all-clear 后重跑 | `logs/live-regression.log`（中断） |
| Live 回归（Web all-clear 后最终） | `files_integration` 6 passed、`group_management_integration` 3 passed、`identity_failure_integration` 1 passed、`pin_integration` 3 passed、`room_message_integration` 7 passed（均 exit 0；与 `contacts_integration` 2 passed 合计覆盖 im-files/im-stickers 后既有回归） | `logs/live-regression-2.log`, `logs/live-regression.log`（contacts） |
| 最终质量门 | `cargo fmt --check` exit 0（`logs/fmt-check-final-2.log`）；`cargo clippy --all-targets --features integration -- -D warnings` exit 0（`logs/clippy-final-2.log`）；无源码/测试改动在最终 bins 构建之后（最终仅测试格式化为空白调整，不改变运行行为） | `logs/fmt-final.log`, `logs/fmt-check-final-2.log`, `logs/clippy-final-2.log` |
| EXPLAIN | `explain_queries.sql` S1–S9 exit 0：S1/S3/S4/S5/S6 收藏点查/批量/keyset 使用 `user_sticker_favorites_pkey`（当前 live 仅有测试产生的少量收藏行，小表上的 Seq Scan/Hash Join 属正常，代表性大规模种子与 P99 归 Verification）；S2/S8/S9 写入 path 为 ModifyTable；S7 来源可见性走 `messages_pkey`/`rooms_pkey`/`room_members_active_pair`；Execution 0.06–0.26 ms；无 ERROR | `logs/explain-stickers.json` |
| impl-files 真实联调 | `full_favorite_e2e.py` **31/31 passed**（Files owner 报告：source_visible/owner 收藏、Outbox user confirm/release、真实 favorite grant 读取/取消后 30s/过期 401、非 owner 收藏发送、来源撤回保留、群解散 scope 保留、临时 worker verify active/inactive；发送取消后 409） | impl-files 证据目录/消息（抄送 lead） |
| Files/Web 最终回归（其他 owner 报告） | impl-files：v4 后 im-files HTTP smoke **28/28**、Files↔Collaboration E2E **31/31**、Files 全量 **34/34 passed**（证据 `docs/engineering/evidence/wechat-im-parity/im-stickers/files/REPORT.md`）；impl-web：打包 Electron `chat-stickers.e2e.mjs` **1/1 passed**、v4 客户端 ALL-CLEAR | 对应 owner 证据/lead 消息 |
| Live worker 日志 | outbox `outbox_batch` 正常发布；Files worker `files_reference_event_applied`（confirm/released matched=1）与 `files_scope_event_applied`（removed 计数）持续收敛；Collaboration 仅出现负面测试预期的 `collaboration_files_reserve_rejected` WARN | 容器日志（未保存到日志文件，命令见证据脚本） |

## 4. 最终状态与剩余边界（非阻塞）

- **最终状态**（`logs/final-state-final.log`, 2026-12-17T08:36:38Z）：HEAD `ea69b4ca…`（分支 `refactor`，全部改动未提交）；迁移版本 1..7；`user_sticker_favorites` 行数 20（测试产生的收藏/墓碑）；FK 0；业务表 13；collaboration `/health/ready` 200；collaboration/outbox 容器自 cutover 后 Up（未再重启）；Files/Identity/Realtime/NATS 未由本 owner 重启；文件 sha256 列表见该日志。
- 全部 live 回归（`files_integration` 6、`pin` 3、`group` 3、`room_message` 7、`identity_failure` 1、`contacts` 2）在 Web all-clear 后通过；`favorites_outbox_e2e`/`outbox_files_e2e --ignored`、EXPLAIN、live smoke 均通过；impl-files 与 impl-web 的真实 v4 结果均已回报通过。
- 剩余（不属本报告通过结论）：独立 Verification（任务组 6/7，含代表性大种子墓碑/热冷用户下 EXPLAIN/P99/并发档位、故障重启两轮、独立 DB/对象核对、证据秘密扫描）；代表性 10 万级 Files/大量墓碑/收藏规模性能预算（本报告 EXPLAIN 仅实现者自测；当前 live favorites 行数小，小表 Seq Scan/Hash Join 属正常，需 Verification 在种子后复核）；Web/im-stickers UI 的完整 Electron 验收由 Web owner/lead 记录；墓碑长期保留/清理与 quotas 为设计未决项。
- 未修改 `0001`–`0006`、G2/pin/im-files artifacts、Files/Web/Realtime/platform/共享 env；未新增 env/服务/端口/NATS 资源；未提交/推送/归档；OpenSpec tasks 未改动/未勾选。
- 需要同窗口：lead 宣布 v4 cutover；Web 同步 v4 客户端（新页段/旧 v3 reset 后重建完整轮次）；Realtime BFF 透传（无代码改动，2MiB/`sync_response_too_large` 保持；WS 仍 v3）。旧 HTTP 客户端残余风险按 im-files 报告记录。
- 窗口后待执行：最终 bins 构建 → `apply_0007.sh` → 验证（`verify_migration_0007.sql`）→ `recreate_services.sh` → live smoke（`scripts/live_smoke_stickers.py`，需调用方从本地 env 注入 realtime caller token 且不打印）→ favorites/Outbox→Files worker E2E（`favorites_outbox_e2e --ignored` + impl-files `full_favorite_e2e.py`）→ live `stickers_integration`/`files_integration`/`sync_v3_integration`/`pin`/`group`/`contacts`/`room_message`/`schema_contract`/`migration_contract`/`outbox_files_e2e --ignored`（`scripts/run_stickers_live_tests.sh`）→ 收藏 EXPLAIN（`scripts/explain_queries.sql`）→ 最终 REPORT/哈希。这些在窗口前保持未测/未执行，不虚报。
- 代表性大种子（5 万收藏/大量墓碑等）EXPLAIN/P99、故障/重启两轮、独立 Verification（任务组 6/7）不由本实现者声称完成；Files worker live favorite 对账与 Outbox user 事件发布需窗口后与 impl-files 联调；收藏 UI/Electron/Main 属 Web owner。
- 未新增 env、服务、端口、NATS 资源、数据库；未修改 Files/Realtime/Web/platform/共享配置或 0001–0006；OpenSpec tasks 未修改/未勾选。
