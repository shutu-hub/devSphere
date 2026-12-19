# openim-im-parity Phase 5：批量导入/备注更新与 Identity 管理员校验（任务 5.5）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.5。状态：**批量导入、批量备注更新、Identity 窄平台管理员校验已实现；真实 PG/Identity 的新增测试、Identity 全量和非 block contacts 回归通过；完整 contacts 的既有 live msgtransfer 消息历史用例仍失败 1 项，5.6-5.8 与 UI 未完成，本文不是最终独立验收声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)、[任务 5.4 证据](../20261218-relationships-friends/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与变更

- Identity 新增窄内部接口 `POST /internal/v1/auth/platform-admin/verify`：
  - 只允许 Collaboration service caller；精确 body `{"user_id":<snowflake id>}`，响应只包含 `{"is_platform_admin":bool}`。
  - 只读取启动时加载的 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` allowlist；不查 `users` 表、不从 `app_manager_level` 推导、不返回 allowlist；未知字段/非法 ID 400，普通用户 token/错误 caller token 401，其他 service caller 403。
  - 已更新 Identity 契约 §3.7、`syncwave-rust/services/identity/README.md`，新增 caller/allowlist/权限负向测试。
- Collaboration 新增两个批量端点：
  - `POST /v1/contacts/import`：仅平台管理员且仅本人关系，精确 `{"user_ids":[...]}`，唯一 1..100；先做 Identity allowlist 校验和真实用户存在性查询，再在一个 PostgreSQL 事务中按无序对排序加锁、按 owner ID 升序锁定版本行；合法新好友建好友并收敛该对 pending 为 accepted、写双方 friend insert 日志，行错误按输入顺序返回。
  - `PATCH /v1/contacts`：本人当前好友批量备注，精确 `{"user_ids":[...],"remark":str}`，唯一 1..100、备注 0..60 个 Unicode 字符（空串清除）；只允许当前好友，仅实际变化时更新备注并写 owner friend update 日志/版本，同值返回 `unchanged`。
- 单条备注/解除好友的既有 HTTP 行为本轮未改语义；5.4 已补齐的 friend insert/update/delete 日志继续由既有 `contacts_integration` 回归覆盖。执行好友日志仍不包含 block 自身 insert/delete（5.6）。
- 本轮无数据库迁移、无 `/v1/sync` v5、无前端/Electron 变更；未重启/切换 live 服务，未提交/推送/归档/部署。新增 Identity dev-dependency 仅用于真实跨服务测试装配。

## 2. API 行为与校验

- 两个批量端点的 envelope 校验一致：`user_ids` 非空、≤100、无重复；未知字段拒绝（导入显式拒绝 `owner_user_id`、备注等）；query 仅允许空。`PATCH /v1/contacts` 额外要求 `remark` 为字符串、长度 ≤60 个 Unicode 字符；缺字段、`null`、61 字符、类型错误均 400 `invalid_request`/现有 JSON 拒绝映射。所有 envelope 错误在写前整体失败。
- 结果按输入顺序返回：`200 {"results":[{"user_id":...,"outcome":"...","code":null|string}]}`；调用者必须逐行检查。导入行 outcome 为 `created|already_friends|error`，错误 code 为 `user_not_found`（Identity 真实用户不存在）、`friend_request_unavailable`（任一方向 block）、`invalid_request`（自身目标）。备注批量 outcome 为 `updated|unchanged|error`，非好友/被拉黑/自身行 code 为 `friendship_required`。
- 导入仅平台管理员可调用：普通有效用户 403 `forbidden`；service token/匿名/无效会话 401 `unauthorized`。管理员也不能传 `owner_user_id` 或为其他用户写关系；Identity 管理员判定只来自 allowlist 权威接口，Collaboration 不复制 allowlist。
- 导入行校验在事务内按输入对应关系执行：已好友幂等，不重复写 insert 日志；不存在/block/自身行不改关系；合法行和各自日志同事务提交。新好友的 pending（任一方向）在同事务收敛为 accepted，拒绝/取消历史不复活。
- 批量备注只修改调用者自己的当前好友；非好友/blocked 行只返回行错误，不触发 Identity 资料读取，不暴露 block 方向。空串清除已存在备注写一条 owner friend update（remark 为 null），清除不存在备注、同值更新均不写事件/版本。
- 导入/更新处理中的外部 Identity 调用在本地事务开启前完成；Identity 不可用返回 `503 dependency_unavailable` 且无写入。数据库/事务错误整体回滚，不返回部分成功。

## 3. 事务、锁序与并发边界

- 两个批量操作先按归一化无序对 `(low,high)` 排序获取 pair advisory lock，再对实际需要的 owner ID 升序 `INSERT ... ON CONFLICT DO NOTHING` + `SELECT ... FOR UPDATE` 锁定版本行，之后才写关系、日志和已锁 owner 的版本增量；结果数组仍保持输入顺序。该锁序与 5.1 §6 的“先 pair、再 owner 版本升序”一致，避免批量与单对操作交叉时的锁反转。
- 导入的目标存在性/管理员校验在事务外，实际关系读写全在同一事务；行分类后再预锁 owner 版本，因此仅对实际会新建好友的 owner 创建版本行，错误/已好友行不产生伪版本。
- 本轮新增测试覆盖事务内部分非法行不影响合法行、pending 收敛、双 owner 日志、幂等/同值、Identity 中止后整次 503 无写入；**批量与 block/remove/record 的真实并发压力、重叠对、数据库故障注入仍是 REL-BATCH-04/5.8 的后续工作，本轮不声称已完成并发验收**。

## 4. 真实验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| Identity 新增平台管理员校验测试 | **1/1 passed**（独立过滤器；含在下方全量 28 项内） | [cargo-test-identity-platform-admin.log](logs/cargo-test-identity-platform-admin.log) |
| Identity `auth_integration` 全量回归 | **28/28 passed**（真实 PostgreSQL/Redis；含 caller/allowlist/权限负向） | [cargo-test-identity-auth-full.log](logs/cargo-test-identity-auth-full.log) |
| Collaboration 新批量跨服务测试 | **1/1 passed**：真实注册/登录会话、真实 PG/Redis、真实 Identity router 与真实 Collaboration router；管理员导入、普通用户 403、service token/匿名 401、混合行错误/顺序、pending 收敛、双 owner 日志、60 字符/空串/同值/无事件、越权与 Identity 中止 503 无写入 | [cargo-test-batch-integration.log](logs/cargo-test-batch-integration.log) |
| 既有非 block `contacts_integration` | **5/5 passed**（申请状态机/查询/并发、好友读面、friend changes lifecycle；含备注/解除/日志与历史保留语义） | [cargo-test-contacts-batch-scope.log](logs/cargo-test-contacts-batch-scope.log) |
| 完整 `contacts_integration`（失败保留） | **5 passed / 1 failed**：仅既有 `block_semantics_are_atomic_private_and_history_preserving` 的 live 消息历史断言失败 | [cargo-test-contacts-full.log](logs/cargo-test-contacts-full.log) |
| 关系游标单测 | **1/1 passed** | [cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log) |
| 失败原因核实 | live `syncwave-s1-msgtransfer-app` 仍是 2026-12-17 启动产物；02:03 UTC 核实近 2 小时 `message_seq_poison reason=unsupported_schema` 15 条（含 01:59 UTC 本套件发送后的 3 条）；未重启/切换 live | [live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log) |
| `cargo fmt --all -- --check` | exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| `cargo check --workspace --locked` | exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| Identity clippy（`--features integration --tests -D warnings`） | exit 0 | [cargo-clippy-identity.log](logs/cargo-clippy-identity.log) |
| Collaboration clippy（`--features integration --all-targets -D warnings`） | **exit 101（既有 lint 失败，不列为通过）**：lib 16 / lib test 18 项，均在未改动的 message accept/persist/transfer/worker/config/service 代码；改动范围无新增 lint（补充按既有分类豁免后新测试 clippy exit 0） | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-clippy-collaboration-new-test.log](logs/cargo-clippy-collaboration-new-test.log) |
| OpenSpec strict / 进度 | 两个 change 均 valid；**31/126**（remaining 95，task_id=39 done=true） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 链接/收口 | 相对链接检查通过；git revision/worktree 与 artifact manifest 见文件 | [links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 5. 真实 Identity 管理员测试装配（环境说明）

- live Identity 容器当前没有 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS`（[live-identity-admin-allowlist.log](logs/live-identity-admin-allowlist.log)，仅输出 absent，不输出配置值），且本轮禁止重启/切换 live。因此需要在真实依赖上验证管理员正向路径，而不能声称 live 已具备管理员会话。
- `relationship_batch_integration` 先通过 live Identity 的真实注册/登录创建测试用户（共享真实 Identity PG/Redis），随后在测试进程内用当前真实 `syncwave_identity` 代码和真实依赖装配一个仅绑定 loopback 的 Identity router，并显式传入测试 allowlist（`build_router_with_generator_and_admin_ids`）；真实 Collaboration router 经 HTTP 调用该 Identity 做会话校验、allowlist 校验和用户存在性查询。测试结束中止该进程内 router；未重启、修改或切换 live 容器。这是真实服务代码/依赖的装配，不是 mock 或固定成功。
- 新测试读取本地未提交的 `syncwave-rust/identity.local.env` 以装配上述 Identity；日志不打印其中秘密值。新增 `syncwave-identity` 为 Collaboration 的 **dev-dependency**（及 `Cargo.lock` 更新）仅用于该测试装配。
- live Identity 目前仍是未包含新接口的旧进程；将本轮代码部署到 live 时，若 Identity 仍旧未包含新接口，`POST /v1/contacts/import` 的依赖校验会失败并映射为整体 503，不会降级为管理员或普通用户成功。本轮未切换 live，部署/切换 Identity 属于后续受控操作。

## 6. 验收映射与剩余边界

- **REL-REMARK-01**：既有申请状态机/隐私用例与新增批量用例覆盖备注 0/1/60/61 字符、空串清除、空值/未知字段、当前好友限制、非好友/blocked `friendship_required`、owner 隔离与同值无事件；单接口由既有 `contacts_integration` 回归（61/空串/未知字段/隐私），批量接口由新用例覆盖（1/60/空串/61/null/未知字段/同值/越权）。路由不从 Identity 查询资料，也不写 Identity。
- **REL-REMARK-02**：既有 `contacts_integration` 覆盖对称解除、重复幂等、双方备注删除、重新好友、双 owner delete 日志和旧 accepted 请求重放不重建关系；新用例覆盖批量路径不破坏已存在的好友/备注/历史日志。**direct 房间/消息/群成员的完整 live 消息历史断言仍受既有 msgtransfer 旧进程阻断**，见 §7；不能把其写成 5.5 通过证据。
- **REL-REMARK-03**：既有 friend changes 用例覆盖 insert/update/delete 序列、同值不事件、清除/重建、分页/游标/快照收敛、owner 隔离与重启式新 app 续读；新用例补充批量同值/60 字符/清除及版本/事件计数。
- **REL-BATCH-01**：真实 Identity allowlist 管理员会话导入成功，普通用户 403、service token/匿名 401；`owner_user_id` 整体 400；Identity 端 caller/allowlist 负向测试通过。live 无 allowlist 的环境事实和进程内真实 Identity 装配见 §5。
- **REL-BATCH-02**：混合有效/已好友/不存在/block/自身行、输入顺序、pending 收敛、双 owner 日志、Identity 中止 503 无写入、envelope 重复/超量/未知字段均覆盖；真实 PG/Identity 与新增测试日志见 §4。
- **REL-BATCH-03**：批量备注 1..100、0..60、空串、同值 unchanged、非好友/blocked 行错误、输入顺序、仅实际变化事件、跨用户隔离与 envelope 负向均覆盖。
- **REL-BATCH-04**：本轮只验证事务原子性、部分非法行与 Identity 故障无伪成功；与真实 block/remove/record 的并发竞态、重叠对、数据库故障注入和独立终态核验仍留待 5.8，不声称完成。
- **其余**：block 自身 insert/delete 日志与黑名单读面属 5.6；`/v1/sync` v5 关系片段依赖 2.4/2.5，属 5.7；真实并发/隐私/故障/UI/Electron 属 5.8 与后续 UI；4.9/4.10 仍受 sync v5 前置阻断。

## 7. 既有环境回归失败（必须显式保留）

完整 `contacts_integration` 运行结果为 **5 passed / 1 failed**。失败项仍是既有 `block_semantics_are_atomic_private_and_history_preserving`：测试在发送消息后查询 direct 房间的 `messages/room_events/outbox` 仍得到 `(0,0,0)`，期望 `(1,1,1)`。本轮在 01:59 UTC 再次触发 live msgtransfer 的 `message_seq_poison reason=unsupported_schema`，02:03 UTC 捕获近 2 小时 15 条；live worker 启动于 2026-12-17T16:36，早于任务 3.7 v2 事件 cutover。未重启/切换 live，因此不能声称完整非消息回归或完整 live 消息历史通过；该失败也不是 5.5 的批量导入/更新代码所引入。

## 8. 边界与下一步

- 本次未修改迁移 0001-0009、未改 Identity 数据库/Redis schema、未操作 live 容器、未提交/推送/归档/部署；未触碰历史 12 个 `ccb` 用户和 Round 22 Push fixture。新测试创建的真实 Identity 用户、好友/备注与日志作为 fixture 留存。
- 5.6 需要实现黑名单查询/分页/指定/全量/增量、block 自身 insert/delete 事件和与好友/申请/备注的原子关系语义；5.7 需要先完成 sync v5（2.4/2.5）再接入关系片段；5.8 需要真实并发/数据库故障/隐私与前端关联数据契约；4.9/4.10 继续受 sync v5 阻断。live 旧 msgtransfer cutover 与 Identity 部署新窄接口需要单独的受控变更授权。

## 9. 结论

任务 5.5 的代码实现和本轮可执行的真实依赖测试已完成：Identity 窄管理员校验与全量回归 28/28，新增批量跨服务测试 1/1，非 block contacts 5/5，游标单测 1/1，fmt/workspace check/Identity clippy 通过；完整 contacts 仍保留既有 live msgtransfer schema 的 1 个失败，Collaboration 全量 clippy 仍保留既有 message worker/service lint 失败。OpenSpec 进度 **31/126**（remaining 95）；5.6-5.8、4.9/4.10、UI 与最终独立验收仍未完成。

## 10. 证据文件

- 代码/配置：[contacts.rs](../../../../../../syncwave-rust/services/collaboration/src/contacts.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[identity.rs](../../../../../../syncwave-rust/services/collaboration/src/identity.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)、[Cargo.lock](../../../../../../syncwave-rust/Cargo.lock)、[relationship_batch_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/relationship_batch_integration.rs)、Identity [http.rs](../../../../../../syncwave-rust/services/identity/src/http.rs)、[auth_integration.rs](../../../../../../syncwave-rust/services/identity/tests/auth_integration.rs)。
- 测试日志：[cargo-test-identity-platform-admin.log](logs/cargo-test-identity-platform-admin.log)、[cargo-test-identity-auth-full.log](logs/cargo-test-identity-auth-full.log)、[cargo-test-batch-integration.log](logs/cargo-test-batch-integration.log)、[cargo-test-contacts-batch-scope.log](logs/cargo-test-contacts-batch-scope.log)、[cargo-test-contacts-full.log](logs/cargo-test-contacts-full.log)、[cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log)、[live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log)、[live-identity-admin-allowlist.log](logs/live-identity-admin-allowlist.log)。
- 质量/收口：[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-identity.log](logs/cargo-clippy-identity.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-clippy-collaboration-new-test.log](logs/cargo-clippy-collaboration-new-test.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 运行脚本：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[run-identity-cargo.sh](logs/run-identity-cargo.sh)、[run-identity-logged.sh](logs/run-identity-logged.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-live-msgtransfer-poison.sh](logs/collect-live-msgtransfer-poison.sh)、[collect-live-identity-admin-allowlist.sh](logs/collect-live-identity-admin-allowlist.sh)、[collect-git.js](logs/collect-git.js)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)。
