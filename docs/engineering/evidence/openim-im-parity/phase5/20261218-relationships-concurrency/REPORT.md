# openim-im-parity Phase 5：关系链并发/隐私测试与前端数据契约（任务 5.8）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.8。状态：**5.8 的真实 PostgreSQL 并发/隐私测试与前端关系数据契约已交付；5.7 仍被尚未完成的 2.4/2.5 `/v1/sync` v5 前置阻塞（当前仍为 v4）；完整 contacts 仍保留既有 live msgtransfer 消息历史失败 1 项，本文不是最终独立验收声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[关系链前端数据契约](../../../../../../docs/engineering/openim-relationships-frontend-data-contract.md)、[G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md)、[任务 5.6 证据](../20261218-relationships-blocks/REPORT.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 范围与前置说明

- 任务 5.7 的 `/v1/sync` v5 关系片段依赖 2.4/2.5；本轮核实当前 `services/collaboration/src/sync.rs` 仍为 `TOKEN_VERSION=4`，且 v5 设计要求的群/申请、会话、通知等权威片段尚无实现基础，因此没有用 v4 结果冒充 v5，也没有修改 sync、Gateway 或 Web 客户端。
- 本轮完成可独立执行的 5.8：
  - 在 `relationship_batch_integration` 中补充真实 PostgreSQL 并发场景；
  - 在 `contacts_integration` 中补充真实 Identity 会话撤销、权限/隐私和响应安全测试；
  - 新增并冻结 [关系链前端数据契约](../../../../../../docs/engineering/openim-relationships-frontend-data-contract.md)，登记到 [G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md)。
- 本轮**未改生产业务代码**（只改测试与文档），无数据库迁移、无 sync v5、无 UI/Electron、无 live 重启/切换、无提交/推送/归档/部署。

## 2. 真实 PostgreSQL 并发测试

`relationship_batch_integration` 在原有管理员 import / 批量备注 / Identity allowlist 用例之后、Identity 故障用例之前增加：

- **重叠批量导入**：同一管理员 A 并发调用 `POST /v1/contacts/import` 导入 `[G,H]` 与 `[H,I]`；两个请求均 200，总结果恰为 3 行 `created` + 1 行 `already_friends`，没有重复建好友；A 的 owner 版本只增加 3，G/H/I 各自版本为 1，各对双方各 1 条 friend insert。
- **重叠批量备注更新**：A 并发调用 `PATCH /v1/contacts` 更新 `[G,H]` 为 `race-gh`、`[H,I]` 为 `race-hi`；两个请求均 200，各行均为 updated（H 被两个批次各更新一次），A 的 owner 版本增加 4，G/H/I 的 update 事件计数分别为 1/2/1；H 最终备注为任一提交值，且与 H 最后一条 update 事件快照一致；A 的 `relationship_changes` 数量、最大 `change_seq` 与 owner 版本相等且序号互异。
- **快照后增量**：并发写入前读取 `/v1/contacts/ids` 的 `snapshot_cursor`，并发结束后用 `/v1/contacts/changes?cursor=<snapshot>` 读取到 **3 条 insert + 4 条 update**，数值序号严格递增、无重复、`has_more=false`；最终 `/contacts/ids` 的快照游标等于最终 owner 版本且包含 G/H/I。
- **批量导入与 block 同对竞争**：A 并发导入 `[F]` 与拉黑 F；最终 F 处于 block 且无好友，A 的 block insert 事件 1 条；若 import 先提交则产生 friend insert + friend delete 且 F owner 版本为 2，若 block 先提交则 import 行为稳定 `error/friend_request_unavailable` 且无 friend 事件。两种合法终态都被断言覆盖。
- 所有并发任务在 20 秒超时内完成；结果数组仍按输入顺序，无锁死或半状态。

## 3. 真实 Identity 撤销、隐私与响应安全测试

`relationship_privacy_revocation_and_response_safety_are_real`：

- 使用真实注册/登录创建 A/B/C/D；A/B 互为好友并分别写私有备注，C→A 留下 pending，A 拉黑 D。
- 使用真实 Identity `POST /v1/auth/logout` 注销 B 的会话；此前 B 的会话可读关系，注销后 B 的 access token 在以下关系读写端点全部 401：好友/ID/增量、申请发送、单条/批量备注更新、拉黑、解除好友、黑名单读写。
- 匿名与真实 Collaboration service token 访问上述公开关系端点全部 401；错误均为低基数 `unauthorized`。
- 注销后的越权尝试不改变数据库：A/B 仍为好友、双方备注仍为 `buddy`/`pal`、C→A pending 仍 pending、A→D block 仍存在、B 未创建对 C 的 pending/block；所有关系响应递归扫描不含资料副本字段（username/display_name/avatar_url/bio/ex 等）、凭据/token、allowlist/admin IDs、blocker/block_reason 或 DSN/internal URL；响应不包含 A/B service token 字符串。
- 对非好友 C 的 `GET /v1/contacts/{c}` 返回稳定 `404 contact_not_found`；A 的会话在 B 注销后仍可正常读取关系。

## 4. 前端关系数据契约

新增 [关系链前端数据契约](../../../../../../docs/engineering/openim-relationships-frontend-data-contract.md)：

- 明确当前实现边界：`/v1/sync` 仍 v4，G2 UI 在 11.5/11.15 更新前继续以 v4 `contacts`/`friend_requests`/`blocks` 完整枚举为权威；5.3-5.6 HTTP 查询/增量端点尚未加入 Electron allowlist，不是 renderer 的第二权威缓存。
- 冻结正式实体形状、TanStack Query 单一缓存所有权与账号/会话命名空间、全量分页完成后原子替换、失败保留旧集合与可靠游标、`reset_required` 重建语义、BFF 2MiB 同 cursor 降 limit 的有界处理、v5 组合游标与双设备收敛边界。
- 冻结 HTTP 增量投影（friend/block changes 共用 owner 版本）不能将单个投影尾游标当作跨 relation 全局游标；renderer 不并行消费两个 HTTP 增量为权威来源，v5 才负责 UI 组合增量。
- 冻结写后必须触发/等待新完整轮次，不用写响应直接补丁集合；批量结果逐行处理；解除好友/拉黑后 direct 历史只读与新门禁；管理员 import 不进入 renderer allowlist；同时明确 11.5/11.15 的 allowlist、失败、空态、隐私、账号切换与真实 Electron 验收要求。
- 已在 G2 UI 合同登记新的关系链前端数据契约和当前 v4/v5 过渡边界；该交付是**契约**，不代表 11.5/11.15 UI 已实现。

## 5. 真实验证

| 验证 | 结果 | 原始日志 |
|---|---|---|
| `contacts_integration` 非 block 回归 | **8/8 passed**（含新增隐私/撤销用例） | [cargo-test-contacts-nonblock.log](logs/cargo-test-contacts-nonblock.log) |
| 新增隐私/撤销用例（单独） | **1/1 passed** | [cargo-test-privacy.log](logs/cargo-test-privacy.log) |
| `contacts_integration` 完整套件（失败保留） | **8 passed / 1 failed**：仅既有 `block_semantics...` 的 live 消息历史断言失败 | [cargo-test-contacts-full.log](logs/cargo-test-contacts-full.log) |
| 批量用例（含新增重叠并发、快照增量、block/import 竞争） | **1/1 passed** | [cargo-test-batch-concurrency.log](logs/cargo-test-batch-concurrency.log) |
| 关系游标单测 | **1/1 passed** | [cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log) |
| `cargo fmt --all -- --check` | exit 0 | [cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| `cargo check --workspace --locked` | exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| Collaboration 全量 clippy | **exit 101（既有 lint 失败，不列为通过）**：lib 16 / lib test 18 项，位于未改动的 message worker/service 代码；新增 contacts/batch 测试在允许既有 lint 分类后各自 exit 0 | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-clippy-contacts-new-tests.log](logs/cargo-clippy-contacts-new-tests.log)、[cargo-clippy-batch-concurrency.log](logs/cargo-clippy-batch-concurrency.log) |
| live msgtransfer 失败核实 | 02:51 UTC 捕获近 2 小时 `message_seq_poison reason=unsupported_schema` 21 条，含 02:45 UTC 本轮 contacts 执行后的 3 条；worker 仍为 2026-12-17 启动产物 | [live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log) |
| OpenSpec strict / 进度 | 两个 change 均 valid；**33/126**（remaining 93，task_id=42 done=true；5.7 仍未完成） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 链接/收口 | 相对链接检查通过；详见 links-check.log、git-revision.log、worktree-status.log、artifact-sha256.txt | [links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 6. 验收映射与边界

- **REL-CONC-03/04**：已有 5.6 的 block 并发和本轮重叠批量的版本/事件/快照增量、block/import 竞争已覆盖；仍非全面持续压力/资源预算，12.4/最终性能复验保留。
- **REL-SEC-01/02/03**：本轮补充真实会话撤销、匿名/service token、越权写无副作用、字段/值响应扫描与稳定错误码；完整端点矩阵/日志注入/错误日志扫描仍与 4.10/12.6 互验。
- **REL-FAIL-01/02/03**：批量用例已有真实 Identity 故障前无写入；历史联系用例有 `/ids` 存储故障 503。数据库事务中途故障注入、提交后响应丢失、两轮服务重启恢复未在本轮完成，保留给 5.7/4.10 或后续故障专项，不能用本轮测试冒充全部 REL-FAIL。
- **REL-FRIEND-06**：并发写入前后快照与 `/changes` 闭合、owner 版本/事件唯一性已新增覆盖；读快照与删除并发窗口的独立压力仍供 5.8 后续/12.4 复核。
- **REL-PERF-01/02/03**：本轮不做性能/容量结论；EXPLAIN、1/5/10 并发抽样、500 成员大关系规模与 v5 同步性能未完成，12.4 与 v5 接入后执行。
- **REL-SYNC-01..04**：5.7 未完成，全部保持 blocked，不能以当前 v4 `/v1/sync` 结果替代 v5；本轮前端数据契约只定义不实现 UI 的边界和未来验收。
- **REL-UI-01..04**：本轮只冻结数据契约并在 UI 合同登记；真实打包 Electron 页面/接口白名单/多端 UI 仍由 11.5/11.13/11.15 实现和验收。

## 7. 既有环境失败与未完成项

- 完整 `contacts_integration` 为 **8 passed / 1 failed**，失败仍是既有 `block_semantics_are_atomic_private_and_history_preserving` 的 live 消息持久化历史断言；02:45 UTC 本轮运行再次出现 `unsupported_schema` poison 警告（02:51 UTC 捕获 21 条/2h）。本轮未重启/切换 live，不能声称 live 消息历史通过。
- 5.7 `/v1/sync` v5 关系片段、5.4/5.6 消息历史测试的 live cutover、数据库事务故障注入/重启恢复、性能/容量、后续 6.x-12.x 能力、真实 Electron UI 与最终独立验收仍未完成。
- 未提交/推送/归档/部署；未修改旧 5.1-5.6 证据目录/REPORT/manifest 或 live 配置。新测试创建的真实 Identity 用户、关系、备注、pending、block 与 change log 留存为测试 fixture，未触碰历史 12 个 `ccb` 用户和 Round 22 Push fixture。

## 8. 结论

任务 5.8 的独立范围已实现：真实 PostgreSQL 并发测试覆盖重叠批量导入/备注更新、快照后增量、import/block 同对竞争和 owner 版本/事件一致性；真实 Identity 会话撤销/权限/响应安全测试通过；前端关系数据契约已冻结并登记。非 block contacts **8/8**、批量回归 **1/1**、游标单测 **1/1**、fmt/workspace check 通过；完整 contacts **8 passed / 1 failed** 的既有 live msgtransfer 失败继续保留，Collaboration 全量 clippy 仍为既有失败。OpenSpec 进度 **33/126**；5.7 因 2.4/2.5 未完成仍保持未完成，不能用 v4 或本轮契约冒充 v5/UI/最终验收。

## 9. 证据文件

- 代码/测试变更：[contacts_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/contacts_integration.rs)、[relationship_batch_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/relationship_batch_integration.rs)；产品业务代码本轮未改。
- 文档：[关系链前端数据契约](../../../../../../docs/engineering/openim-relationships-frontend-data-contract.md)、[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)。
- 测试日志：[cargo-test-contacts-nonblock.log](logs/cargo-test-contacts-nonblock.log)、[cargo-test-contacts-full.log](logs/cargo-test-contacts-full.log)、[cargo-test-privacy.log](logs/cargo-test-privacy.log)、[cargo-test-batch-concurrency.log](logs/cargo-test-batch-concurrency.log)、[cargo-test-contacts-cursor-unit.log](logs/cargo-test-contacts-cursor-unit.log)、[live-msgtransfer-poison.log](logs/live-msgtransfer-poison.log)。
- 质量/收口：[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log)、[cargo-clippy-contacts-new-tests.log](logs/cargo-clippy-contacts-new-tests.log)、[cargo-clippy-batch-concurrency.log](logs/cargo-clippy-batch-concurrency.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
- 运行脚本：[run-collaboration-cargo.sh](logs/run-collaboration-cargo.sh)、[run-collaboration-logged.sh](logs/run-collaboration-logged.sh)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)、[collect-live-msgtransfer-poison.sh](logs/collect-live-msgtransfer-poison.sh)、[collect-git.js](logs/collect-git.js)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)。
