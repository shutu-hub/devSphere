# G2 Collaboration 实现与自测证据报告

日期：2026-12-16；分支 `refactor`；基础 HEAD `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`（工作树未提交，符合本轮授权；本报告不宣称独立验收通过、不宣称 S7 passed）。证据目录：`docs/engineering/evidence/wechat-im-parity/g2/collaboration/`。文件哈希与工作树指纹见 `logs/workspace-fingerprint.txt`。

## 1. 结果摘要

- 已实现并应用 Collaboration G2 迁移 `0003_contacts_and_blocks.sql`、`0004_group_management.sql`：真实项目库 `_sqlx_migrations` 现为 1–4，业务表 12 张（新增 `friend_requests/friendships/contact_remarks/user_blocks`），`rooms` 四字段、成员 `admin` 角色、active owner 部分唯一索引、preflight、runtime DML 授权（无 TRUNCATE/DDL），FK=0、UUID=0；既有 19 个 active direct pair 幂等回填 19 条 friendship。
- 已实现联系人/好友申请/私有备注/黑名单、无序对 advisory lock 与终态幂等/冲突、反向 pending 自动接受；拉黑原子解除好友+清双方备注+终结 pending、通用失败码、解除不恢复关系；权威集合只经 `/sync` v3 完整枚举（不新增 HTTP GET 列表）。
- 已实现单聊好友门禁（新建 direct/新消息键，旧 ACK 优先）、群创建/邀请好友门禁、owner/admin/member 权限矩阵、个人禁言/全员禁言、群主转让、退出/移除、群资料版本、解散终态；角色/禁言/转让/资料/全员禁言不写 Outbox/控制事件；仅成员集合变化写一条房间级 `room.member.changed` 与目标控制事件；`membership-snapshot` 对 disbanded 返回 200 空成员 + 当前 `acl_version`。
- 已实现 `/internal/v1/sync` 与房间 `after_change` 共享 token codec **v3**：`contacts/friend_requests/blocks` 页段、keyset/`limit+1` 分页、旧 v2 token → `reset_required`（sync/room scope）、成员列表顶层 `acl_version`、RoomSummary `status/mute_all/profile_version` + `membership.muted_until`、RoomDetail `announcement`。
- 真实 PostgreSQL/Identity 集成测试：**30 个通过，0 失败**（Collaboration lib 10 + 集成 20），覆盖迁移 fresh/升级/重复/失败回滚、schema 约束/权限、联系人状态机/并发/隐私、群管理权限矩阵/版本/事件最小化/解散/snapshot、sync v3 分页/reset、旧 P1/S3 回归；`cargo fmt --check`、`clippy --workspace --all-targets --features integration -- -D warnings` 通过；`cargo test --workspace --locked` 在默认 bridge 网络下 **72 passed / 0 failed**（含 Realtime owner 已修复的 37 个单测）。
- 新的 `collaboration-server` 已构建并重启项目自有 `syncwave-s1-collaboration-app`，`http://127.0.0.1:17002/health/ready` 200（postgres/nats ok）；Identity 17001 200；真实容器 smoke（注册/登录→好友申请→接受→建群→改资料→成员列表→全员禁言→发送被拒/owner 可发→/internal/v1/sync v3→旧 v2 token 409→解散→snapshot 空成员）通过，见 `logs/smoke.log`。
- 代表性种子（50k 用户 ID、20k rooms、300k 成员、251k friendships、100k remarks、100k+ 申请/黑名单、1M messages）+ 31 条 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` 无 Seq Scan、命中索引；SQL 清单见 `SQL-INVENTORY.md`。完整 P99/并发预算未在本轮完成，明确列为剩余验证。
- 未提交/推送/归档/部署；未修改其他服务源码、共享 crate、根构建、配置、OpenSpec、tasks、AGENTS、docs（证据目录除外）。注：`cargo fmt --all` 可能在 22:40:57 对 `services/realtime/src/{error,gateway,internal}.rs` 做了纯格式调整（见 §7）。

## 2. 实现内容

### 2.1 迁移（仅追加 0003/0004）

- `services/collaboration/migrations/0003_contacts_and_blocks.sql`：`friend_requests`（pending 无序对部分唯一 `LEAST/GREATEST`、incoming/outgoing 部分索引、状态/形状/长度/非自重 CHECK）、`friendships`（规范化 `user_low<user_high` PK + `(user_high,user_low)` 反向索引）、`contact_remarks`（1–60 字符、非自）、`user_blocks`（PK、非自）；仅对 `rooms.type='direct'` 且两成员 current active 的旧 pair 回填 friendship（`ON CONFLICT DO NOTHING`）；runtime SELECT/INSERT/UPDATE/DELETE 授权；无 FK/UUID。
- `services/collaboration/migrations/0004_group_management.sql`：preflight（每个 active group 恰一 active owner、direct 零 owner，违规 RAISE 中止并回滚整个迁移）；`rooms.status/announcement/profile_version/mute_all` 及 CHECK（direct 禁止群字段、announcement≤500、profile_version≥1、status active|disbanded）；`room_members.role` CHECK 扩展 admin；`room_members_active_owner` 部分唯一索引；无新表。

### 2.2 业务代码

- **联系人**（新增 `src/contacts.rs`）：Identity 存在性（事务外）→ `pg_advisory_xact_lock(hashtextextended('contacts:<low>:<high>',0))` → 锁内复验/写入。申请（新雪花 ID、同向重复返原、反向自动接受、已是好友 outcome、block 通用失败）、accept/reject/cancel（角色校验、无关用户 404 contact_request_not_found、终态幂等/冲突、accept 同事务建 friendship 且不建房）、备注 upsert/删除（仅好友、仅本人）、解除好友（对称、幂等、不清房间/群/block/pending 历史）、拉黑（确保 block、删 friendship、清双方备注、按方向终结全部 pending）、解除拉黑（只删自己 block）。
- **群管理**（`src/service.rs`）：创建/邀请好友门禁（群创建初始成员批量 `unnest` 校验、邀请人为 active 成员且与目标当前好友）；`change_member_role`、`update_room_profile`、`transfer_owner`、`set_mute_all`、`disband_room`；`remove_member`/`mute_member` 重写为权限矩阵与 no-op/实际变化才增 `acl_version`；`send_message` 增加 room status、direct friendship、群 `mute_all` 门禁且保持原 ACK/指纹优先；`membership_snapshot` 检查 room status；`ensure_active_member` 校验 active；`ROOM_SUMMARY_SELECT`/RoomSummary/RoomDetail/MemberListResponse 新字段；`acl_version`、`profile_version` 独立递增；disband 逐成员升序 control/counter + 单条 room-level outbox（不新增 event_type）。
- **同步**（`src/sync.rs`）：token v3 payload 新增六个分段字段；v2 旧 token 明确 `UnsupportedVersion → reset_required`；新页段 SQL 与 round 完成条件；friendship/contact 三段的 `limit+1` 分页与 completion；`after_change` 共享 v3 codec（旧 room v2 token → reset scope=room）。
- **HTTP/错误**（`src/http.rs`、`src/error.rs`）：注册全部新路由；新稳定错误码 `friendship_required`403、`friend_request_unavailable`403、`contact_request_conflict`409、`contact_request_not_found`404、`user_not_found`404、`profile_version_conflict`409、`acl_version_conflict`409、`mute_all_active`403、`not_group_room`409；新请求结构拒绝未知字段；404/405/400 统一 envelope 保持。
- **最小事件集合**：联系人/黑名单/角色/个人禁言/转让/群资料/全员禁言/置顶（后续）不写 Outbox/控制/WS；邀请/移除/退出各写一条 `room.member.changed`（aggregate_version=acl_version）+ 目标控制；disband 写一条房间级 `room.member.changed(operation=disbanded)` + 逐成员 `room.removed`；创建沿用 `room.created`。`outbox.rs` 未改（仍 4 类事件、schema_version=2）。

### 2.3 文件清单

- 修改/新增：`syncwave-rust/services/collaboration/src/{lib.rs,error.rs,http.rs,service.rs,sync.rs,contacts.rs}`、`migrations/0003_contacts_and_blocks.sql`、`migrations/0004_group_management.sql`、`tests/{migration_contract.rs,schema_contract.rs,room_message_integration.rs,contacts_integration.rs,group_management_integration.rs,sync_v3_integration.rs}`、`Cargo.toml`、`README.md`。
- 证据：`docs/engineering/evidence/wechat-im-parity/g2/collaboration/{REPORT.md,SQL-INVENTORY.md,scripts/*,logs/*}`。

## 3. 环境、命令与结果

环境：WSL Ubuntu-22.04 Docker；固定 Rust 镜像 `rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57`；项目 compose 网络 `syncwave-s1-20261215_default`；env 显式绝对路径：`.env`、`p1-tests.local.env`、`collaboration.local.env`、`collaboration.migrate.local.env`（未混入 identity.local.env 的 Redis 配置）；未打印/写入密码、token、DSN。数据库 PostgreSQL 17.11。

| 验证 | 命令 / 方式 | 结果 | 证据 |
| --- | --- | --- | --- |
| 构建 Collaboration bins | `cargo build -p syncwave-collaboration --bins --locked` | exit 0 | 构建输出（见本轮日志）；目标卷 `/target/debug/collaboration-{server,migrate,outbox}` 已更新 |
| 真实迁移 | 项目网络运行 `/target/debug/collaboration-migrate`（真实 migrator 角色；`collaboration.migrate.local.env`） | exit 0；`_sqlx_migrations` 4 条 | 迁移后快照 `logs/after-migration.txt`；最终 DB 状态 `logs/service-state.txt` |
| Migration contract（真实 PG） | `cargo test -p syncwave-collaboration --features integration --tests --locked -- --test-threads=1` | 4 passed（既有库升级+重复；fresh 临时库 migrator/runtime；legacy v2 升级/仅 active direct 回填/历史不变/admin/owner 唯一/direct CHECK；0004 preflight 失败全 DDL 回滚） | `logs/collaboration-integration.log` |
| Schema contract | 同上 | 1 passed（12 表、FK=0、UUID=0、ID 列类型、新约束负向、pending 无序对唯一、runtime DML/无 TRUNCATE/无 DDL/跨库拒绝） | 同上 |
| 联系人集成 | 同上（真实 Identity/PG） | 2 passed（状态机/备注隐私/黑名单原子性与历史保留/并发 accept-block、双 accept、反向并发；sync 联系人/申请/黑名单；无 Outbox/控制事件副作用） | 同上 |
| 群管理集成 | 同上 | 3 passed（群资料版本/no-op/权限；角色/禁言/全员禁言权限矩阵与旧 ACK；owner 转让/移出/退出/解散/snapshot 空成员/最小事件；创建/邀请/500 成员容量/解散/10 并发邀请/10 并发角色 no-op/转让竞争/10 并发解散/共享成员并发解散） | 同上 |
| Sync v3 集成 | 同上 | 2 passed（三段完整枚举与 limit=1 分页、status pending 字段、token 绑定/篡改/v2 reset、RoomSummary 群字段、membership.muted_until、room after_change v3/旧 token reset、房间摘要无 announcement/pin 字段） | 同上 |
| 既有 P1/S3 回归 | 同上（room_message_integration、identity_failure_integration） | 7 + 1 passed（fixture 改为先真实建立好友；旧断言按新权限矩阵/最小事件更新） | 同上 |
| 库内单测 | 同上 | 10 passed（v3 codec/绑定/未知版本/游标/UUID 拒绝等） | 同上 |
| fmt/clippy | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --features integration --locked -- -D warnings` | exit 0 | `logs/fmt-clippy.log` |
| Workspace 测试 | `cargo test --workspace --locked`（默认 bridge 网络） | exit 0；72 passed（Collaboration 10、Identity 11、Platform 5、http_contract 3、rules 6、Realtime 37） | `logs/workspace-test.log` |
| 真实容器 smoke | `node --env-file=syncwave-rust/collaboration.local.env docs/.../scripts/smoke.mjs` | ok=true；列出 10 个步骤全部符合预期 | `logs/smoke.log` |
| 真实运行健康/容器 | `docker ps -a` + `/health/ready` + DB 查询 | 9 个 syncwave-s1 容器全部 Up；collaboration 17002 ready 200；identity 17001 ready 200；DB migrations 4/FK 0/12 业务表 | `logs/service-state.txt` |
| SQL 清单/EXPLAIN | 独立临时 schema `g2_explain`（同库，迁移 0001–0004 + 代表性种子，完成后 DROP CASCADE）执行 31 条 `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` | 无 Seq Scan；点查/页段命中预期索引；执行时间 0.03–4.87ms（见 summary） | `SQL-INVENTORY.md`、`logs/explain-raw.txt`、`logs/explain-summary.{json,md}`、`logs/explain-seed-counts.txt`、`scripts/{explain_seed.sql,explain_queries.sql,parse_explain.py}` |
| 迁移后 DB 快照 | `scripts/after-migration.sql`（经 admin psql） | 迁移后 13 表（含 `_sqlx_migrations`）、FK=0、UUID=0、19 friendships 回填、19 direct/73 group owner 不变量、runtime grants 仅 DML | `logs/after-migration.txt` |

运行中容器（`logs/service-state.txt`）：`syncwave-s1-collaboration-app`（新二进制；我重启）、`syncwave-s1-identity-app`、`syncwave-s1-20261215-{postgres,redis,nats}-1`（我启动了先前已 Exited 的项目自有基础设施与 Identity）、`syncwave-s1-{realtime-app,realtime-b-app,outbox-app,router-app}`（Realtime owner 启动并用于真实链路）；未触碰其他项目容器/卷。

开发/测试过程中出现并处理的失败（均先调查后修复，未放宽产品断言）：

- 初始实现对旧 `room_message_integration` 的直接建房/群邀请/事件计数断言不兼容：按 G2 以真实 `/v1/contacts/requests`+accept 建立好友、将 B 邀请 C 改为真实好友后成功、mute 不再写 `room.member.changed`，测试更新后全通过。
- 新测试初次失败为测试期望错误：block 后 A 仍与 C 是好友（sync contacts 不应为空）、群成员邀请前未建立 B-C 好友、未变更轮次时签名 token 可相同；均已修正测试断言/前置，未弱化产品要求。
- `cargo test --workspace` 在 `--network host` 下 platform `http_contract` 一项把 `127.0.0.1:1` 判为 `timeout` 而非 `unavailable`（host 网络端口行为差异）；切换默认 bridge 网络（真实集成仍用项目网络）后全绿，非产品代码问题。
- 期间 `syncwave-realtime` 的单测 `mismatched_room_snapshot_is_rejected_and_cache_evicted` 由 Realtime owner 在并行开发中修复；最终 workspace 测试 37/37 通过。

## 4. 跨服务契约与协作

- 已向 impl-web / impl-realtime / lead 发送冻结契约：sync v3 三段字段与 token 前缀、RoomSummary/RoomDetail/成员列表字段、联系人/群管理路由与状态码、稳定错误码、好友门禁与最小事件、disbanded snapshot 行为等；并已通知后端真实服务就绪与真实容器 smoke 结果。实现与发送契约一致，未发现需要偏离 lead 冻结的不可行点。
- 真实链路由 Realtime owner 使用运行中的 Collaboration app 完成并报告通过：sync v3 页段/reset/重连/WS v2、2MiB 最坏页/超限 `sync_response_too_large`、Router 事件最小化/移除/解散/重放、Router 重启恢复、snapshot 失败驱逐缓存（owner replay 1、removed member 0）；其证据在 `docs/engineering/evidence/wechat-im-parity/g2/realtime/20261216-apply/`。该链路使用我的 v3 服务/纯成员快照/解散事件实现，验证了跨服务契约。
- 响应细节补充：`POST /v1/rooms/{id}/owner-transfer` 的 RoomDetail 中 `membership` 为**调用者（原 owner）**转让后的新成员身份（`role:"member"`）；新 owner 角色通过成员列表/详情/后续 sync 收敛。已单独通知 impl-web。

## 5. 未完成/剩余事项（不冒充完成）

- 根 `tests/fixture/` 中 `collaboration_budget.mjs`、`collaboration_negative_baseline.test.mjs`、`s7_seed.mjs` 等本轮未由我修改（非我所有权）：它们若直接创建 direct/group、假设旧邀请/角色/事件语义，需要夹具 owner 按好友门禁与新事件语义更新。Realtime owner 已更新 `realtime_*.mjs`/`sync_*.mjs` 并报告真实链路；Web/Electron 侧由 impl-web 负责。
- 完整 G2 性能验收：1/5/10 并发档、每接口 ≥1000 有效样本 P50/P95/P99、吞吐/资源/锁等待/连接预算；2 MiB `/sync` 上限由 Realtime owner 真实测量；本轮仅有单次真实 EXPLAIN 与功能并发测试。
- 故障恢复矩阵的 Collaboration 重启/停依赖/响应丢失/游标过期组合与真实 Outbox/Router 全量回归由 lead/Realtime/最终独立验收统筹；本轮由 Realtime owner 的真实链路部分覆盖。
- 其余 G2 tasks（OpenSpec 中 5.2–5.4、6.x UI/Electron、7.1 负向基线、7.2 完整 P99、7.3 故障矩阵、7.4 全量预算、7.5 完整索引、7.6/7.7 独立验收）不在本次 Collaboration 实现所有权内或未完成；未勾选/未修改 OpenSpec tasks。
- 未做：pin/files/stickers/群头像/DND；未新增依赖/修改根 Cargo；未改 `0001/0002` 迁移；未部署/提交/推送/归档。

## 6. 证据文件索引

- `REPORT.md`（本文件）、`SQL-INVENTORY.md`
- `scripts/`: `baseline.sql`（迁移前 DB 基线）、`after-migration.sql`（迁移后 schema/索引/授权/回填检查）、`state.sql`（最终 DB 状态）、`smoke.mjs`（真实容器 G2 冒烟）、`explain_seed.sql`、`explain_queries.sql`、`parse_explain.py`
- `logs/`: `smoke.log`、`collaboration-integration.log`、`fmt-clippy.log`、`workspace-test.log`、`explain-raw.txt`、`explain-summary.json`、`explain-summary.md`、`explain-seed-counts.txt`、`service-state.txt`、`workspace-fingerprint.txt`

## 7. 过程备注（诚实披露）

- 本轮对项目自有基础设施/Identity 容器执行过启动（它们在我开始前均为 Exited(255)），随后只重启了 `syncwave-s1-collaboration-app` 一次；未停止/重启其他项目容器或其他项目资源。realtime/outbox/router 容器由 Realtime owner 启动。
- `cargo fmt --all` 在 workspace 级别运行时，文件时间戳显示 `services/realtime/src/error.rs`、`gateway.rs`、`internal.rs` 于 22:40:57 被更新，匹配格式化执行时间，**疑为仅代码格式化**（无语义修改；Realtime owner 之后已重新构建/测试/真实链路通过）。由于这些文件不属于我所有权且随后由 owner 持续修改，我未回滚/未再触碰；特此报告给 lead/Realtime 复核。
- 集成测试通过真实 PostgreSQL、真实 Identity 与真实 Redis/NATS（协作服务的集成测试以真实 HTTP router/服务装配运行；实际网络入口另由 smoke 与 Realtime 真实链路覆盖）；未使用 mock 或内存替身。迁移测试中的 fresh 临时库需要 `.env` 的 `PG_ADMIN_PASSWORD`，临时库/临时 schema 均在测试结束后删除。
- 本轮测试在项目开发库留下新增测试数据（rooms/成员/申请/备注/blacklist/outbox 等），未做清理（符合项目既有测试做法）；未修改 0001/0002 或破坏旧数据。
