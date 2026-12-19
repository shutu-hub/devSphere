# openim-im-parity Phase 5：关系链契约与验收计划冻结（任务 5.1）

日期：2026-12-18（Asia/Shanghai；命令日志为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 5.1。状态：**关系链契约/验收计划冻结及文档覆盖校验完成；无业务代码或迁移改动，5.2-5.8 与相关 UI 尚未实现，不是功能或独立验收通过声明**。

关联：[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[关系链规格](../../../../../../openspec/changes/openim-im-parity/specs/openim-relationships/spec.md)、[G2 验收计划](../../../../../../docs/engineering/g2-contacts-groups-acceptance-plan.md)、[G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮变更

- 新增 [openim-relationships-contract.md](../../../../../../docs/engineering/openim-relationships-contract.md)：冻结关系链端点、字段、状态机、权限/隐私、并发/幂等、0009 迁移计划、`/v1/sync` v5 交付边界、G2/OpenIM 差异、前端入口和错误码。
- 新增 [openim-relationships-acceptance-plan.md](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)：冻结 5 个 Requirement、14 个 Scenario、22 个关系公开方法与路径、49 个 `REL-*` 用例 ID、真实 PG/Identity/Realtime/Electron 依赖、fixture/预算、故障/并发/隐私/性能/UI 门槛和验收退出条件。
- 更新 OpenSpec design 的契约索引（新增 `openim-relationships` 行）、总体验收计划 §3.2、G2 UI 合同（关系链扩展说明）、程序计划 §3.12/§3.13、证据索引，以及已勾选任务 5.1。
- 无数据库迁移、无 Rust/TypeScript 实现、无 live Identity/Collaboration/Realtime 配置变更；未修改 4.1-4.8 证据及其冻结 manifest。

## 2. 冻结内容摘要

- **端点**：保留 G2 发送申请、接受/拒绝/取消、备注、对称解除好友、拉黑/解除拉黑写端点；新增申请收/发分页/指定/计数查询、好友列表/指定/ID/`isFriend`、好友与黑名单 changes/ID 快照、黑名单分页/指定、批量导入/批量备注更新，共 22 个关系方法与路径。
- **状态机/事务**：好友申请 `pending → accepted|rejected|cancelled`，每请求新雪花 ID、同方向 pending 幂等、反向 pending 自动收敛为好友；好友对称删除；备注 owner 私有；拉黑同一事务解除好友/清双方备注/终结 pending，解除拉黑不恢复关系；既有单聊好友门禁、历史可读和群聊不受影响继续保留。
- **权限/隐私**：所有查询/修改绑定认证用户；普通用户只能访问自己的关系；黑名单不反显、被拉黑方得到通用 `friend_request_unavailable`、关系响应无公开资料副本、撤销会话后拒绝读取；服务 token 不能当用户访问公开关系端点。
- **`POST /v1/contacts/import`**：冻结为**仅平台管理员且仅本人关系**；普通用户仍只能走好友申请，不提供自助绕过申请直接加好友。所需 Identity 平台管理员内部校验尚未实现，由任务 5.5 前置落地；在该校验存在前端点必须保持不可用。平台管理员身份只来自 Identity allowlist，不能用 `app_manager_level` 推导。
- **迁移计划（5.2）**：Collaboration 0009 前向迁移新增 `relationship_versions`、`relationship_changes` 及请求/好友/黑名单查询索引；不修改既有表字段、不新增外键、不回填历史变更；runtime 最小 DML 权限；写入关系与 owner 版本/不可变事件日志同事务，`/ids` 快照游标与 `/changes` 无漏接。5.2 需真实 PG 升级/重复/约束/权限回归。
- **G2/OpenIM 差异**：对称好友、反向自动接受、请求 ID 不复用、始终启用好友门禁、拉黑清理关系、无资料副本、增量日志、管理员受限导入、批量仅更新私有备注、OpenIM `isPinned`/`ex`/`handleMsg` 不纳入本能力等均在契约 §2.2 显式列出；不在本任务放宽既有隐私规则。
- **同步边界**：`/v1/sync` 当前仍为 v4；v5 token/组合游标与关系 fragment 接入由 2.4/2.5/5.7 完成。本轮没有修改 `/v1/sync`，REL-SYNC 用例在 v5 未完成前保持未完成/`blocked`。
- **前端入口**：G2-B/C/D/E/F/H 继续对应通讯录/新朋友/添加朋友/联系人资料/建群/只读态；管理员批量导入不进入 renderer/Preload allowlist，批量备注更新本阶段无新增 UI；新查询/增量端点只有在更新 UI 合同后方可登记精确白名单。

## 3. 验证结果

本轮无新增/修改可编译业务代码，因此未运行 cargo/pnpm 构建或功能测试；任务 5.1 的验证范围为文档覆盖、链接、任务状态和 OpenSpec 校验，不把文档校验冒充功能通过。

| 验证 | 命令/结果 | 原始日志 |
|---|---|---|
| 关系链契约/计划覆盖校验 | `node check-relationships-contract.js`：documents=10；OpenSpec design 链接存在；requirements=5 missing=0；scenarios=14 missing=0；contract_endpoints=22 plan_endpoints=22 missing=0；case_ids_defined=49 referenced=49 undefined=0 once_only=0；差异/DDL/UI 锚点通过；failures=0，退出码 0 | [contract-coverage-check.log](logs/contract-coverage-check.log) |
| 同步 v5/4.9 依赖核实 | `node check-sync-v5-blocker.js`：当前 `TOKEN_VERSION=4`/`TOKEN_PREFIX="v4"`；任务 2.4、2.5、4.9 在 `tasks.md` 均为未勾选；协议契约写明 2.4/2.5 负责 sync v5 token/页段 | [sync-v5-blocker.log](logs/sync-v5-blocker.log) |
| OpenSpec strict（当前 change） | `openspec validate openim-im-parity --strict`，退出码 0 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec strict（受影响旧 change） | `openspec validate im-openim-message-pipeline --strict`，退出码 0 | [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 进度 | 任务 5.1 完成后 **27/126**（remaining 99），`task_id=35 done=true` | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| 相对链接 | 详见 [links-check.log](logs/links-check.log) | 同左 |
| git/工作树/清单 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) | 当前文件 SHA-256 清单，含本报告、契约、计划、检查脚本与日志；不包含秘密或忽略的 env 文件 |

当前 OpenSpec 任务状态：**27/126**，剩余 99；任务 4.9 在 `/v1/sync` v5 前置未完成前保持未勾选。

## 4. G2/OpenIM 差异审计结论

- G2 已有好友申请/好友/备注/拉黑语义保留，已新增的 22 个关系端点/字段与 G2 当前只靠 `/v1/sync` 完整枚举的差异在契约 §2.2 表格逐项列出。
- OpenIM `ImportFriends` 的 admin-only 权限被保留并收紧为“仅本人关系”；普通用户不得自助导入绕过精确用户名好友申请；该权限依赖 Identity 权威 allowlist 的窄内部校验（5.5 前置）。
- OpenIM 的 `isPinned`、`ex`、请求 `ex`/`handleMsg` 等字段未纳入本 capability 当前规格；已记录为显式差异，未来如需引入须另行更新契约、迁移与验收计划。请求 ID 不复用、对称好友、反向自动接受、始终启用的好友门禁和拉黑清理关系均是 G2 已批准/沿用的产品规则，不在本轮静默放宽。
- 差异审计与前端入口映射均在契约中，而非只存在于本报告或口头说明；验收计划按 Requirement、Scenario、端点与 case ID 覆盖。

## 5. 边界、依赖与未完成事项

- **任务 5.2-5.8 未实现**：迁移、查询/写端点、增量日志、批量操作、黑名单、真实并发/隐私/故障/性能和 `/v1/sync` v5 接入均留给后续任务；本报告不构成其通过。
- **任务 4.9 不完成**：当前 `/v1/sync` 是 v4，任务 2.4/2.5 未实现，Identity 资料/设置/权限接入 `/v1/sync` v5 无法在本轮伪造；因此没有勾选 4.9，也没有对 live 服务做同步切换。下一步需先补齐 sync v5 及其片段依赖。
- **批量导入权限依赖**：Identity 尚无供 Collaboration 校验平台管理员 allowlist 的窄内部接口；REL-BATCH-01/02 在 5.5 落地该依赖前应保持 `blocked`，不得以普通用户自助导入或 `app_manager_level` 代替。
- **UI/性能/同步用例**：REL-UI、REL-PERF、REL-SYNC 等已冻结但未执行；真实 Electron、EXPLAIN/1-5-10 并发、双设备 `/v1/sync` v5 证据由后续任务/独立验收提供。
- **数据/运行环境**：本轮没有迁移、数据库写入、备份/恢复、服务重启、容器/live 环境变更；4.1-4.8 冻结证据和 manifest 未改写。历史 12 个 `ccb` 测试用户及 Round 22 Push fixture 残留不由本任务触碰。
- 任务 3.9 的 64 KiB 内容 + JSON 转义超过 256 KiB NATS 流上限仍 **blocked**；本任务未涉及或宣称修复。

## 6. 结论

任务 5.1 的关系链契约与验收计划冻结完成：5 条 Requirement、14 个 Scenario、22 个关系方法与路径、49 个用例 ID 均有覆盖，G2/OpenIM 差异、权限/隐私、0009 迁移计划、增量同步边界和前端入口已冻结。文档覆盖脚本和 OpenSpec strict 通过，进度 27/126。任务 5.2-5.8、相关 UI 及 4.9/4.10 仍未完成；后续按依赖先实现 5.2 及关系链功能，并在 sync v5 前置具备后再进入 4.9/4.10。

## 7. 证据文件

- 覆盖/依赖/进度脚本：[check-relationships-contract.js](logs/check-relationships-contract.js)、[check-sync-v5-blocker.js](logs/check-sync-v5-blocker.js)、[capture.js](logs/capture.js)、[check-links.js](logs/check-links.js)、[collect-openspec-progress.js](logs/collect-openspec-progress.js)。
- 校验日志：[contract-coverage-check.log](logs/contract-coverage-check.log)、[sync-v5-blocker.log](logs/sync-v5-blocker.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[links-check.log](logs/links-check.log)、[git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt)。
