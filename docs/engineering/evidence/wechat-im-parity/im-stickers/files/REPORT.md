# im-stickers — Files 侧（tasks 3.x / 0.3）实现者自测证据

日期：2026-12-17；执行：impl-files；分支 `refactor`；基线 revision `ea69b4ca...`（未提交，无 commit/push/archive）。范围：仅 `syncwave-rust/services/files/**`（`src/service.rs`、`src/store.rs`、`src/worker.rs`、测试、README、Cargo test target）与 `docs/engineering/evidence/wechat-im-parity/im-stickers/files/**`。**未修改** platform/shared、其它服务源码、OpenSpec artifacts、迁移/文件 schema、NATS 资源/ACL、compose/env；未重启 Collaboration/Identity/Realtime/NATS。Files-owned 容器按 lead 批准于 07:13:40Z 重建并重启一次（详见第 3 节）。**本报告是实现者自测，不是最终独立验收；最终结论由独立 Agent 签署。**

**实现者自测结果（Files 侧）：passed** — Files 全量 34/34、fmt/clippy/check exit 0；真实 v4 窗口 `full_favorite_e2e.py` **31/31**、Files+Identity+PG+MinIO+NATS favorite 生命周期 live E2E **10/10**、im-files live 回归 **28/28 + 31/31**、补充 EXPLAIN 全部有索引且无业务表 Seq Scan；真实 live Collaboration favorite API/grant/verify/Outbox user 全链路已在该窗口通过（详见第 4 节）。最终独立验收/性能预算仍待后续。

## 1. 实现内容（增量、不破坏 im-files）

### 1.1 Reserve（对应 task 3.1 / 0.3①）

`services/files/src/service.rs::validate_file_for_reserve`：

- `message` + `use='sticker'`：
  - `use_basis='owner'`：保持 owner==actor、`purpose='sticker'`、ready、安全位图。
  - `use_basis='favorite'`：接受受信 Collaboration 断言；不要求 owner、不要求 file.purpose（按 im-stickers spec “favorite 信任当前收藏断言并校验 ready/安全位图”），校验 ready + 安全位图。
- `sticker_favorite`（`ref_id=user_id`、`scope_id=NULL`、`ref_version=favorite_version`、恰 1 个 item）：
  - `use='favorite', use_basis='owner'`：owner==actor、`purpose='sticker'`、ready、安全位图。
  - `use='favorite', use_basis='source_visible'`：受信来源断言；只校验 ready + 安全位图（不要求 owner/purpose）。
- `image`/`file`/`room_avatar` 的 owner-only 与 purpose 规则保持 im-files 原样。
- 未知/非法 type/use/use_basis 组合由 `validate_reserve_shape` 原子拒绝（400 `invalid_request`）；文件事实拒绝为 `reference_forbidden`（403）；file 不存在/非 ready 为 `file_unavailable`（404/409 映射按既有稳定错误）；版本规则（同版本幂等、更高版本重置未确认、较低版本 409 `reference_version_conflict`）未变。失败在单事务内回滚，无部分预留。Files 不回调 Collaboration、不以 `file_references` 推断收藏资格。
- 说明：im-files 初版交付时 `source_visible`/`favorite` 也要求 purpose='sticker'；本变更按 im-stickers spec/design 收紧为“trusted assertion 只验自身 ready/bitmap”，owner 路径保持严格。该差异已通知 impl-collaboration-files（其 im-stickers 实现也总是对 purpose=sticker 文件走 owner/source_visible 路径，无契约冲突）。

### 1.2 事件消费（task 3.2）

- 既有通用 `apply_reference_event` 已支持 `ref_type='sticker_favorite'`（`scope_id` 必须缺省/NULL；confirm 只确认匹配预留，release 只删除 `ref_version < 事件版本` 的行，重复/乱序/迟到安全；`file.scope.released` 仍只删 `message`/`room_avatar`，保留 favorite）。本变更新增真实 NATS/DB 覆盖，不需要新消费代码。
- 已接受 Outbox 用户聚合事件（Files 只看到既有 8 字段 envelope + schema 2 + 最小 data）：`aggregate_type=user` 是 Collaboration Outbox 字段，Files stream/subject/ACL 不变；真实 NATS 测试验证 confirm/release/scope/poison。
- 毒事件：带 `scope_id` 的 favorite 事件在 `valid_reference_data` 即被拒绝（`unexpected_reference_scope`），不进入 DB；DLQ 路径沿用 im-files 的“先持久 DLQ 再 ACK/失败 NAK”规则（im-files 真实 NATS poison 测试覆盖）。

### 1.3 Worker verify/reconcile（task 3.3 / 0.3②）

- `store::select_unconfirmed_for_reconcile` 的 `ref_type` 集合加入 `'sticker_favorite'`（`file_references_reserved_idx`，仍 LIMIT/batch 有界）。
- `worker::reconcile_cycle`：将选中预留按 family 拆成 `message`/`room_avatar` 与 `sticker_favorite` 两个各自 ≤50 的 verify 调用；每个 family 独立处理/记录失败。**这是兼容性保护**：Collaboration 0006（im-files 版本）不认识 favorite verify 时会对含 favorite 的整批返回 400；分批保证既有 message/room_avatar 对账不被阻塞，同时 favorite 预留保留。v4 上线后 favorite family 走同一个 `/internal/v1/file-references/verify`：`active=true` → 版本等值守卫下确认；`active=false` → 仅释放与请求 `ref_version` 相同的未确认行；verify 失败/超时/缺结果/响应缺项 → 保留、绝不伪造确认/释放。旧版本 verify 快照不能确认/释放已被更高版本取代的行（store 版本守卫测试）。
- verify 请求 item 对 favorite 序列化为 `{"file_id","ref_type":"sticker_favorite","ref_id":user_id,"scope_id":null,"ref_version"}`；已确认 impl-collaboration-files 的 `VerifyInputItem.scope_id` 为 `Option` + `#[serde(default)]`，且其收藏 verify 语义为 `active = 存在 && removed_at IS NULL && favorite_version==ref_version`、`current_version=favorite_version`（无行 0）——与 Files 消费一致。
- **实盘验证状态**：v4 窗口（2026-12-17 16:24+08，0007 应用、collaboration+outbox recreate）后，真实 worker favorite verify/对账 E2E 已通过：active favorite 预留经真实 Collaboration verify 确认、伪造 inactive favorite 预留被释放（见 4.1，`logs-full-favorite-e2e.txt`）。Files 同时用真实 PG/NATS/worker 验证选择、版本守卫、确认/释放、verify 失败保留路径（非 mock）。

### 1.4 Grant purpose `sticker_favorite`（task 3.4 / 0.3④）

- `grants.rs` 已有 `purpose=sticker_favorite` 验证；`service::authorize_read` 对 `GrantPurpose::StickerFavorite` 校验文件 ready + 安全位图，不查 `file_references`、不访问 Collaboration，不因收藏取消/来源撤回而本地撤销（旧 grant ≤30s）；不返回其它用户 metadata/存在性。
- 测试覆盖：真实测试签名的 favorite grant 读 content/thumbnail/metadata、错用户/错文件/过期/非安全位图拒绝；v4 窗口真实 Collaboration `/v1/file-grants` context `{"kind":"sticker_favorite"}` 的完整读取链路已通过（content/thumbnail，见 4.1）。
- 无新增 HTTP 接口/路由/字段；Files 读取仍先经 Identity `sessions/verify`（既有）。

### 1.5 未改动/边界

- 无 Files 迁移/schema/索引变化（沿用 `im-files` 0001 的 `file_references` 复合主键/CHECK/索引与三索引；favorite 复用既有 `sticker_favorite` 约束）。
- 无 platform/deploy/compose/env/NATS 资源配置变化；无新服务/端口/consumer/stream/DLQ；无需停止其它服务。
- 未实现（属 Collaboration/im-stickers 或后续范围）：`user_sticker_favorites` 表/sequence/墓碑、收藏 add/remove API、收藏 Outbox `aggregate_type=user`、发送 sticker 的 owner/favorite 资格选择与事务内复验、`/v1/file-grants` favorite context、`/sync` v4、Realtime v4 透传、Web/Electron UI、最近使用、收藏上限/限流；Files 不提供收藏列表/关系读取。

### 1.6 Outbox Worker / 平台配置核对（task 3.6）

- Subject 映射沿用既有 `file.reference.confirmed/released → events.files.file_reference.{confirmed,released}`；`events.files.file_reference.>` 已被既有 Files stream/outbox ACL 覆盖，收藏事件不新增 subject/stream/DLQ/consumer，也不需要修改 `nats.conf`、`nats_p1_setup`、compose 或 env。
- Files 事件消费者不解析 Outbox 的 `aggregate_type`（其 envelope 仅 8 字段）；收藏事件与 message/room_avatar 事件在 Files 侧走同一版本/确认/释放代码路径。真实 Files stream/ACL/consumer 已在 im-files 验证；本次新增真实 NATS favorite 事件测试（`nats_favorite_events_confirm_scope_release_are_real`）验证 confirm、room scope release 保留 favorite、release 在真实 NATS + PG + MinIO 上生效。
- Outbox `aggregate_type='user'`、schema 2、`aggregate_id=user_id`、`aggregate_version=favorite_version`、data 省略 `scope_id` 与 subject 路由属 Collaboration/Outbox owner（0007 迁移与 user aggregate CHECK、`subject_for` 映射、Outbox Worker 重放）；Files 已确认其 payload 形状与本文契约一致，且 v4 窗口真实 live 路由已通过（收藏 confirm/release 经 user aggregate→Files stream→Files worker，见 4.1）。

## 2. 变更文件

- `syncwave-rust/services/files/src/service.rs`：reserve trusted-basis 验证规则（owner/favorite/source_visible）。
- `syncwave-rust/services/files/src/store.rs`：未确认对账选择包含 `sticker_favorite`。
- `syncwave-rust/services/files/src/worker.rs`：verify 分 family 调用 + 处理（仍 ≤50/批）。
- `syncwave-rust/services/files/tests/sticker_favorites_integration.rs`（新）：reserve 矩阵/版本/原子性；favorite confirm/release/scope/毒事件/grant/GC/消息引用独立；对账选择/版本守卫/verify 失败保留。
- `syncwave-rust/services/files/tests/nats_events_integration.rs`：新增真实 NATS favorite confirm/scope/release 测试。
- `syncwave-rust/services/files/Cargo.toml`：新增 `sticker_favorites_integration` 测试 target。
- `syncwave-rust/services/files/README.md`：收藏引用/verify/event/grant 边界说明。
- 证据：`docs/engineering/evidence/wechat-im-parity/im-stickers/files/**`（本报告、SQL 增量清单、脚本、日志/EXPLAIN）。

## 3. 重建/重启与真实环境核对

- 构建：`cargo build -p syncwave-files --bins --locked` exit 0（`logs-build.txt`）。
- 经 lead 批准、并与 impl-collaboration-files 对齐窗口（其最终全量回归在重启后 exit 0）后，仅重启 Files-owned 容器：`docker restart syncwave-s1-files-app`、`docker restart syncwave-s1-files-worker-app`，约 4 秒；未重启 Collaboration/Identity/Realtime/NATS，未改 DB/MinIO/env/卷（`logs-restart.txt`）。
- 重启后：Files `127.0.0.1:17005` `/health/ready` 200 且包含 required `postgres` + `object_storage`；容器 `Up`；worker `files_worker_started`；Identity/Collaboration/Realtime 端口保持健康（`logs/live-resources.txt`）。
- 真实依赖：PostgreSQL（`syncwave_files` + migrator/runtime）、MinIO `syncwave-files` 私有桶、NATS `SYNCWAVE_FILES_REF_EVENTS`/`SYNCWAVE_FILES_REF_DLQ`/`files-reference-reconciler`、Identity 真实会话验证；无 mock/SQLite。

## 4. 测试与真实 E2E

| 检查 | 命令/入口 | 结果/退出码 |
| --- | --- | --- |
| 编译 | `cargo check -p syncwave-files --all-targets --features integration --locked` | exit 0 |
| 构建 binaries | `cargo build -p syncwave-files --bins --locked` | exit 0 |
| 格式 | `cargo fmt -p syncwave-files -- --check` | exit 0（`logs-fmt-check.txt`） |
| Clippy | `cargo clippy -p syncwave-files --all-targets --features integration --locked -- -D warnings` | exit 0（`logs-clippy.txt`） |
| Files 全量测试 | `cargo test -p syncwave-files --features integration --locked -- --test-threads=1`（项目网络/真实 PG+MinIO+NATS） | exit 0：**34 passed / 0 failed**（17 unit + 17 integration：gc 4、migration 2、nats 3、reference 2、schema 1、**sticker_favorites 3**、upload 2）（`logs-files-all-tests.txt`） |
| Files 最终全量测试（v4/Web all-clear 后） | 同上 | exit 0：**34 passed / 0 failed**（含新增 favorite metadata 断言；`logs-files-all-tests-final.txt`） |
| 真实 NATS favorite 事件 | `nats_events_integration`（同上） | confirm/room-scope release 保留 favorite/favorite release 均真实 NATS+PG+MinIO 通过（3/3） |
| Favorite Rust 集成 | `sticker_favorites_integration`（同上） | 3/3：basis 矩阵/版本/原子性；favorite events/grant/GC/消息引用独立/scope 保留；对账选择/版本守卫/verify 失败保留 |
| Live Files+Identity+PG+MinIO+NATS favorite 生命周期 E2E | `python3 docs/.../im-stickers/files/scripts/favorite_http_e2e.py` | **10/10 pass**（真实上传 sticker、sticker_favorite reserve scope NULL、真实 NATS outbox user confirm/release、live worker 确认+bound、owner-bound 无 grant 404、scope release 保留 favorite、release 删引用但文件与真实 MinIO 对象保留） |
| im-files 回归（重启后） | im-files `files_http_smoke.py` | **28/28 pass** |
| im-files 真实 Files↔Collaboration 回归（重启后） | im-files `files_collab_e2e.py` | **31/31 pass**（真实 Identity/Collaboration/Files grant/verify/outbox） |
| im-files 回归（v4 cutover + Web all-clear 后） | im-files `files_http_smoke.py` / `files_collab_e2e.py` | **28/28、31/31 pass**（`logs-im-files-http-smoke-v4.txt`、`logs-im-files-collab-e2e-v4.txt`） |
| 补充 EXPLAIN | `scripts/explain_favorites.py` | 100k files + 215k refs（含 20k 旧未确认 favorite）；F15 reconcile 0.161ms 使用 `file_references_reserved_idx`；favorite reserve 0.118/0.471ms；confirm 0.285/0.407ms；release 0.144/0.428ms；GC 分支 23.098/18.759ms，均无业务表 Seq Scan（`logs/explain/SUMMARY.md`、`logs-explain-favorites.txt`） |
| Platform 回归（无改动，确认共享平台未受影响） | `cargo test -p syncwave-platform --locked -- --test-threads=1`（项目网络） | exit 0：**16 passed / 0 failed**（lib 5、http_contract 3、rules 8）（`logs-platform-tests.txt`） |
| 秘密扫描 | `scripts/secret_scan_stickers.py` | clean（详见 `logs-secret-scan.txt`） |
| 指纹/状态 | `scripts/snapshot_stickers.sh` | `logs/revision-and-status.txt`、`logs/workspace-fingerprint.txt`、`logs/live-resources.txt` |

说明：`logs-files-all-tests.txt` 的 34 passed 对应最终生产代码（reserve 验证/verify 分批/对账选择）与当时测试集；之后在 `sticker_favorites_integration.rs` 增加“favorite grant 读 metadata/错用户省略”断言并单跑该 target 3/3 通过。v4 窗口、Web all-clear 后已在最终源码（含该断言）上复跑完整 Files 测试：`logs-files-all-tests-final.txt` **34 passed / 0 failed，exit 0**（17 unit + 17 integration，明细同第 4 节）。fmt/clippy/check 已在最终源码上重跑并通过。

### 4.1 真实 full Collaboration favorite E2E（v4 窗口：31/31 passed）

`scripts/full_favorite_e2e.py` 已准备并 py_compile 通过，覆盖：真实账号/好友/房间、来源 sticker 收藏（真实 Collaboration reserve→Files→Outbox user→NATS→Files worker）、fan 自上传 sticker 无来源收藏（Files owner basis）、真实 favorite grant 读取 content/thumbnail、非 owner 从收藏发送 sticker（Files message favorite basis）、来源撤回保留收藏、取消后新 grant 立即省略+旧 grant≤30s 仍可读+过期 401+取消后发送拒绝、群解散 scope release 保留收藏并仍可读、重新收藏后真实 worker favorite verify active 确认与伪造 inactive 预留释放。

v4 窗口：impl-collaboration-files 应用 live 0007（版本 1..7）并 recreate collaboration/outbox；lead 发出 GO 后运行 `scripts/full_favorite_e2e.py`。**结果：31/31 passed，exit 0**（`logs-full-favorite-e2e.txt`）；运行期间 Files 容器未重启、未触碰 Identity/Realtime/NATS/Collaboration。

真实链路覆盖（全部真实 Identity/Collaboration/Files/PG/MinIO/NATS）：
- A 上传 sticker（purpose=sticker、safe bitmap、thumbnail）并发送 sticker 消息（Files owner basis）→ fan 从当前可见来源消息添加收藏（真实 Collaboration reserve→Files sticker_favorite reserve→本地收藏+Outbox user confirmed→Outbox Worker→NATS→Files worker 确认）。
- fan 自上传 sticker 无来源消息添加收藏（Files owner basis）成功并经 Files 确认。
- 真实 Collaboration `/v1/file-grants` `context.kind=sticker_favorite` 签发 grant → Files content 200（字节一致）与 thumbnail 200；仅 Files 本地验证，无回调。
- fan 非 owner 从活跃收藏发送 sticker 消息成功（Collaboration 选择 `use_basis=favorite`，Files message reserve 接受）；对应 message ref 经事件确认。
- 来源 sticker 消息撤回后：Files message ref 被释放，favorite ref 仍 active；fan 仍能获得 favorite grant；来源撤回不影响收藏。
- 取消收藏：DELETE 204 → Outbox user release → Files favorite ref 被严格更高版本释放；新 favorite grant 立即省略；旧 grant 仍可读（Files 无回调，≤30s 窗口）；真实 30s 过期后 401 `file_grant_expired`；取消后 fan 发 sticker 被拒（409）。
- fan 从自己已发送的 sticker 消息重新收藏（更高版本）成功并经 Files 确认；临时额外 reconcile worker（reconcile_after=0、1s 周期）用真实 Collaboration verify：active favorite 预留被确认（active），伪造的无收藏 inactive favorite 预留被释放（inactive）。
- 群创建、群 sticker 消息来源收藏、owner 解散群（scope room release）→ Files 删除该群 message refs、保留 favorite ref；fan 离开/群解散后仍获 favorite grant 并读取成功。

说明：`logs-full-favorite-e2e.txt` 的运行在 v4 cutover 后、impl-web 的 Electron v4 E2E 窗口请求暂缓前已完成；之后按协调暂停写测试等待 Web all-clear。真实 live 结果绑定当时 revision/环境，见 `logs-full-favorite-e2e.txt` 与 `logs/revision-and-status.txt`。

v4 窗口收尾（impl-collaboration-files 通知，2026-12-17）：在 Web 最终 all-clear 后，其余 Collaboration live 回归全部通过——files_integration 6/6、group_management 3/3、identity_failure 1/1、pin 3/3、room_message 7/7、contacts 2/2，加上 stickers 4、sync v4 2、schema 1、migration 4、favorites_outbox_e2e 1/1、outbox_files_e2e 1/1、live smoke、EXPLAIN、fmt/clippy 全绿；最终迁移 1..7、favorites 行 20、FK0、表 13、collaboration health 200；collaboration/outbox 自 cutover 后未再重启，Files/Identity/Realtime/NATS 未重启。其报告 §3.1 同步记录了本报告 Files 结果（`docs/engineering/evidence/wechat-im-parity/im-stickers/collaboration/20261217-apply/REPORT.md`）；Files 侧此后无进一步 live 写入。

## 5. 剩余项/风险

- 最终独立验收与 S7 最终复核未执行；本报告仅实现者自测。未提交/推送/归档/生产部署。
- v4 窗口真实 full favorite E2E 已通过（31/31，见 4.1）；本报告范围内已无真实集成阻塞。
- 性能预算（1/5/10 并发≥1000 样本 P99、100k 真实 MinIO 对象）不在本次 Files 增量自测内；仅补充了变更 SQL 的真实 EXPLAIN。
- 真实 worker favorite verify/reconcile 在真实 Collaboration 上的 active/inactive 路径已通过 4.1 的临时 worker 验证；live Files worker 的默认 1h horizon/5min 周期未单独等待（与此前 im-files 相同的窗口限制）。
- Web Electron Stickers v4 E2E/同步 v4 客户端、Realtime `/sync` v4 透传属 Web/Realtime owner 的验证范围，本报告未据其通过代替 Files 范围结论；v4 cutover 且 Web all-clear 后 Files 侧已复跑 im-files 回归（28/28、31/31）与最终 Files 全量（34/34）。
- 未做真实 MinIO/PostgreSQL 容器停止-恢复；对象/行清理失败重试、缺失对象、GC 竞态等沿用 im-files 真实测试（本次未回归全部故障注入脚本，但 Files 全量测试含 GC 竞态/孤儿对象）。
- 收藏用户链路/UI/sync v4/Outbox Worker 真实收藏事件由 Collaboration/Web/Outbox owner 交付；Files 不实现收藏关系/列表/最近使用/上限/限流，不修改 im-files artifacts/迁移。

## 6. 证据索引

- 本报告、`SQL-INVENTORY-DELTA.md`
- 脚本：`scripts/favorite_http_e2e.py`、`scripts/full_favorite_e2e.py`、`scripts/explain_favorites.py`、`scripts/secret_scan_stickers.py`、`scripts/snapshot_stickers.sh`
- 日志：`logs-check.txt`、`logs-build.txt`、`logs-restart.txt`、`logs-fmt-check.txt`、`logs-clippy.txt`、`logs-files-all-tests.txt`、`logs-files-all-tests-final.txt`、`logs-sticker-favorites-tests.txt`、`logs-nats-events-tests.txt`、`logs-favorite-http-e2e.txt`、`logs-full-favorite-e2e.txt`、`logs-im-files-http-smoke-after-restart.txt`、`logs-im-files-collab-e2e-regression.txt`、`logs-im-files-http-smoke-v4.txt`、`logs-im-files-collab-e2e-v4.txt`、`logs-platform-tests.txt`、`logs-explain-favorites.txt`、`logs/explain/`、`logs-secret-scan.txt`、`logs/revision-and-status.txt`、`logs/workspace-fingerprint.txt`、`logs/live-resources.txt`。
