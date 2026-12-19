# openim-im-parity Phase 12：八类 capability 验收计划审计（任务 12.1）

日期：2026-12-19（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 12.1（task_id=115）。状态：**任务 12.1 完成八类 capability 验收计划审计；现有验收计划与当前 spec/契约一致并均有 Apply 前冻结记录，阶段门槛、故障/恢复、并发/规模预算、blocked 条件和证据路径均已覆盖；不修改八份冻结计划，不声称 capability 实现或最终独立验收通过**。OpenSpec 进度 **83/126**（remaining 43，task_id=115 done=true）。

关联：[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../README.md)、[计划审计日志](logs/plan-audit.log)、[OpenSpec 验证日志](logs/openspec-validate-openim-im-parity.log)。

## 1. 任务与范围

本任务为八个 capability 补充/核对真实依赖验收计划，并验证：

1. 计划与当前 OpenSpec spec / 契约一致；
2. 引用真实 PostgreSQL、Redis、NATS JetStream、MinIO、Identity、Collaboration/Relationships、Groups、Conversations、Messages、Notifications、Object/Files、Realtime Gateway、Web/Electron 组件（按 capability 适用范围）；
3. 每份计划明确阶段门槛、故障/恢复与不安全/失败场景、并发/规模/性能预算、blocked 条件和证据路径/规则；
4. 每份计划有 **Apply 前冻结**证据。

本任务只做文档/计划审计，不修改生产代码、迁移、数据库、NATS/Redis、Web/Electron、compose 或 live 服务；**没有启动容器/服务栈**，没有执行 capability 实现测试或最终独立验收。验收计划原本已在各阶段实现前冻结；本轮只对这些冻结输入做当前一致性审计。若后续实现改变规格，应同步修订计划并重新冻结，不能用本审计代替实现证据。

## 2. 审计方法与输入

- **当前规格**：`openspec/changes/openim-im-parity/specs/openim-{identity,relationships,groups,conversations,messages,notifications,object-files,client}/spec.md`，共 **44 个 Requirement、133 个 Scenario**。
- **验收计划**：八份 `docs/engineering/openim-*-acceptance-plan.md`；冻结来源为任务 4.1、5.1、6.1、7.1、8.1、9.1、10.1、11.1 的契约/计划冻结证据（见下表）。
- **自动核对**（[audit-acceptance-plans.js](scripts/audit-acceptance-plans.js)，日志 [plan-audit.log](logs/plan-audit.log)）：逐 capability 检查计划、契约、spec、冻结报告存在；计划引用当前 spec/契约；冻结报告提及对应计划；检查 `冻结`/`门槛|门禁|前置|退出条件`/`故障|失败|不可用`/`并发`/`预算|规模|性能|门槛`/`blocked`/`证据` 以及各 capability 的真实依赖关键词；核对 spec Requirement 标题或**已人工核对的等价分组标题**；输出当前计划、spec、冻结报告的 SHA-256。自动检查只看事实和关键词，最终语义结论采用下面的逐项人工复核。
- **人工核对**：将当前 spec 的 44 个 Requirement 和 133 个 Scenario 与对应计划的覆盖矩阵、用例 ID 和分组说明逐项比对。identity/relationships/groups 的计划直接出现全部 spec Scenario 标题；conversations 在 §5 以 6 组覆盖全部 16 个 Scenario 概念；messages/notifications/object-files/client 使用自有的 `MSG-*`/`NTF-*`/`OBJ-*`/`CLI-*` 用例 ID，计划 §2/§3 将每个 spec 领域映射到用例。审计确认所有 Requirement 和 Scenario 领域均有计划覆盖，未发现缺口。
- **冻结状态说明**：冻结报告中的原始 artifact 哈希记录的是冻结时点；后续实现任务会在同一计划中追加状态/执行结果（除 client 计划外均有更新），所以当前文件哈希与冻结时哈希不必相同。冻结记录仍作为“Apply 前冻结”的历史证据保留；本轮不修改八份计划文件内容。

## 3. 结果总表

| capability | 验收计划 | spec Requirement / Scenario | 冻结任务与证据 | Requirement 覆盖 | Scenario 覆盖 | 审计结论 |
|---|---|---|---:|---|---|---|
| `openim-identity` | [openim-identity-acceptance-plan.md](../../../../../../docs/engineering/openim-identity-acceptance-plan.md) | 6 / 17 | 4.1 — [REPORT](../../phase4/20261218-identity-contract/REPORT.md) | 6/6 精确标题 | 17/17 精确标题 | 通过；§1 执行门槛，§4.10 故障，§4.11 并发/性能 |
| `openim-relationships` | [openim-relationships-acceptance-plan.md](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md) | 5 / 14 | 5.1 — [REPORT](../../phase5/20261218-relationships-contract/REPORT.md) | 5/5 精确标题 | 14/14 精确标题 | 通过；§1 门禁，§2.1/§4.7 故障，§2.2 并发/调用量 |
| `openim-groups` | [openim-groups-acceptance-plan.md](../../../../../../docs/engineering/openim-groups-acceptance-plan.md) | 6 / 17 | 6.1 — [REPORT](../../phase6/20261218-groups-contract/REPORT.md) | 6/6 等价分组（§2/§3） | 17/17 精确标题 | 通过；计划冻结、§3 任务级用例、§4 真实依赖/预算；跨服务故障由 §4/12.3 补充 |
| `openim-conversations` | [openim-conversations-acceptance-plan.md](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md) | 6 / 16 | 7.1 — [REPORT](../../phase7/20261218-conversations-contract/REPORT.md) | 6/6 等价分组（§5） | §5 分组覆盖全部 16 个 Scenario（4 个精确标题） | 通过；§2 前置、§6 退出，CONV-FAIL-01/CONV-PERF-01 |
| `openim-messages` | [openim-messages-acceptance-plan.md](../../../../../../docs/engineering/openim-messages-acceptance-plan.md) | 7 / 25 | 8.1 — [REPORT](../../phase8/20261218-messages-contract/REPORT.md) | 7/7 精确标题 | §2/§3 用 MSG-* 覆盖全部 25 个领域的计划用例 | 通过；§1/§4 门槛与退出，MSG-FAIL-01，MSG-PERF-01/02 |
| `openim-notifications` | [openim-notifications-acceptance-plan.md](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md) | 5 / 16 | 9.1 — [REPORT](../../phase9/20261218-notifications-contract/REPORT.md) | 5/5 精确标题 | §2/§3 用 NTF-* 覆盖全部 16 个领域的计划用例 | 通过；§1 依赖/并发规则，§3.5/§4 故障/DLQ/退出 |
| `openim-object-files` | [openim-object-files-acceptance-plan.md](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md) | 4 / 11 | 10.1 — [REPORT](../../phase10/20261218-object-files-contract/REPORT.md) | 4/4 精确标题 | §2/§3 用 OBJ-* 覆盖全部 11 个领域的计划用例 | 通过；§1/§4 真实依赖/退出，OBJ-FAULT-01，§1 并发/预算 |
| `openim-client` | [openim-client-acceptance-plan.md](../../../../../../docs/engineering/openim-client-acceptance-plan.md) | 5 / 17 | 11.1 — [REPORT](../../phase11/20261218-client-contract/REPORT.md) | 5/5 精确标题 | §2/§3/§4 用 CLI-* 覆盖全部 17 个领域的计划用例 | 通过；§1/§4 规则与退出，CLI-SEND/SYNC/STREAM/PERF，失败/恢复随 11.x/12.3 验证 |

- 自动审计结果：八份计划 `checks_failed=none`；**8/8 capability、44/44 Requirement、8/8 冻结证据**通过；详见 [plan-audit.log](logs/plan-audit.log)。计划与 spec 的 SHA-256 及冻结报告 SHA-256 在日志中。
- **等价覆盖说明**：groups 与 conversations 的计划使用分组式 Requirement 覆盖而非 spec 标题的逐字复制；日志记录六个 groups 别名和六个 conversations 别名并确认对应计划章节存在。conversations、messages、notifications、object-files、client 使用计划自有用例 ID，不逐字复制 spec Scenario 标题；人工核对覆盖矩阵与用例定义后确认无 spec Requirement/Scenario 领域遗漏。等价分组不等于删除或降低验收断言。

## 4. 五要素逐项核对

| capability | 阶段门槛（冻结/入口/退出） | 故障与恢复（capability 内 + 跨服务） | 并发/规模/性能预算 | blocked 规则 | 证据路径/规则 |
|---|---|---|---|---|---|
| `openim-identity` | §1 执行门槛；4.1 冻结；§5 证据顺序/判定 | §4.10 故障、恢复与幂等；§4.9 安全负向 | §2.2 fixture；§4.11 并发、调用量、SQL/索引 | §1 外部条件不可用时 blocked；不得 mock | §1/§5；`phase4/.../REPORT.md` 等阶段证据 |
| `openim-relationships` | §1 范围、门禁与当前状态；5.1 冻结；§6 退出条件 | §2.1 真实故障注入；§4.7 故障/同步/并发/安全用例 | §2.2 最低调用量、1/5/10 并发、SQL/索引 | §1/§4.7；依赖不可用记录 blocked | §2.2、§6；phase5 阶段报告 |
| `openim-groups` | 标题/§1 计划随 6.1 冻结；§3 按 6.2-6.11 用例；§4 真实依赖与证据规则 | §3.3/§3.5 事务原子性/并发竞争；§3.7 旧快照与 fail-closed；跨服务故障由总体验收 §4/12.3 | §4 真实依赖、1/5/10 并发、500 成员、性能/容量由 12.4 复核 | §1/§4；缺失依赖 blocked，不能用替身 | §4；phase6 各任务报告 |
| `openim-conversations` | §2 前置与基线；§6 退出条件；7.1 冻结 | CONV-FAIL-01 依赖失败不假空；CONV-DESTROY-01 重启/重试/idempotence；§4.5/§4.6 恢复/收敛 | CONV-PERF-01；1/5/10 并发/大规模集合；SQL/索引目标 | §1/§5/§6；未实现项 blocked | §1 证据规则、§4 用例矩阵；phase7 报告 |
| `openim-messages` | §1 范围/证据规则；§4 预算、分母与退出条件；8.1 冻结 | §3.7 MSG-FAIL-01；MSG-STREAM-01/02/03/04 终态/故障/重启 | §3.7 MSG-PERF-01/02；§4；8.10 冻结的搜索预算 | §1/§3.7；真实供应商/设备缺失 blocked | §1/§4；`phase8/.../REPORT.md`；所有 MSG-* 日志 |
| `openim-notifications` | §1 范围/证据规则；§4 退出条件；9.1 冻结 | §3.5 任务/重试/DLQ/可恢复性；NTF-FAIL-01/REPLAY-01；worker 重启/重启恢复 | §1 至少 20 次调用、1/5/10 并发、provider/task 延迟/积压 | §1/§4；真实 FCM/GeTui/JPush 凭据/真机 blocked | §1/§4；phase9 报告与原始日志 |
| `openim-object-files` | §1 范围/证据规则；§4 退出条件与预算；10.1 冻结 | §3.3/OBJ-FAULT-01 MinIO/PG/Files/worker 停止重启与恢复；OBJ-REF-03 | §1 至少 20 次调用、1/5/10 并发；§4 预算/EXPLAIN/资源 | §1/§4；外部条件不可用 blocked | §1/§4；phase10 报告与原始日志 |
| `openim-client` | §1 范围/证据规则；§4 执行任务映射与退出条件；11.1 冻结 | §3.2/§3.4 依赖/网络/重连/失败状态；CLI-SYNC-01/SEND-01/STREAM-01/02；跨服务故障由 12.3 | CLI-PERF-01 的规模/并发/指标；数值阈值留待 11.14/总体验收冻结（当前未冒称完成） | §1/§4；真实渲染/设备/供应商缺失 blocked，不能用浏览器/mock 替代 | §1/§4；phase11/各 11.x 报告与打包 Electron 证据 |

**跨切面说明**：故障矩阵中的跨服务停机/重启/网络断裂/队列/DLQ 等统一由总体验收计划 §4 和任务 12.3 执行；本审计确认每份 capability 计划均定义了该 capability 内的失败、越权、并发原子性、依赖失败和恢复/退出规则，或明确以 12.3 补充。计划不能替代任务 12.3 的真实故障演练；未执行项按计划保持 blocked/未完成。

**明确的后续/未冻结项**：

- `openim-client` 的 CLI-PERF-01 在计划中已经冻结规模（≥500 成员、长历史、搜索/流式/批量/媒体）、1/5/10 并发档和测量指标，但数值阈值按计划由 11.14/总体验收冻结；本审计不把该后续门禁写成已达标。
- 8.17 的完整 1/5/10 分钟、500 成员/50 发送者矩阵、8.2-8.7/8.16-8.18 的消息能力、11.2-11.16 的 UI/Electron 工作等仍按任务清单未完成；验收计划已覆盖这些未来任务，不等于它们已通过。
- 真实 FCM/GeTui/JPush 凭据/目标设备等外部 blocked 条件仍按各计划登记；不能用 stub/mock 或旧版本证据抵消。

## 5. 验证结果

| 检查 | 结果 | 日志 |
|---|---|---|
| capability 计划自动审计 | **8/8 capability 通过；checks_failed=none；44/44 Requirement；8/8 冻结报告** | [plan-audit.log](logs/plan-audit.log) |
| OpenSpec validate | `Change 'openim-im-parity' is valid`，exit 0 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log) |
| OpenSpec 进度 | **83/126**，remaining 43，task_id=115 done=true（任务 12.1 已勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| Markdown 相对链接 | **4815 条相对链接 / 133 个 Markdown 文件全部存在**（exit 0） | [link-check.log](logs/link-check.log) |
| 秘密扫描 | 19 个 env 文件 / 81 个疑似秘密值；11 个证据文件 + 13 个额外计划/文档，**matches=0**（exit 0） | [secret-scan.log](logs/secret-scan.log) |
| 环境/revision | 仅文档审计；无服务栈启动；Node 24.24.0 / pnpm 10.10.0 | [environment.log](logs/environment.log)、[git-revision.log](logs/git-revision.log) |

- 自动审计脚本退出码 0（详见 [plan-audit.log](logs/plan-audit.log)）；计划、spec 和冻结报告哈希见该日志。没有运行 Rust/Cargo、pnpm 测试、容器、数据库或真实服务测试，因为 12.1 的验证对象是计划文档，其真实依赖执行由各 capability 的实现/验收任务承担。
- 本轮未修改八份 capability 验收计划文件；只新增本审计证据与总体验收计划中的审计索引/结果说明。实现状态仍以各 capability 的实施报告和任务清单为准。

## 6. 结论与边界

1. 八类 capability 均有独立的真实依赖验收计划，共同覆盖当前 spec 的 44 个 Requirement 和 133 个 Scenario；每份计划均有 Apply 前冻结记录（任务 4.1、5.1、6.1、7.1、8.1、9.1、10.1、11.1）。
2. 阶段门槛、故障/恢复、并发/规模预算、blocked 规则和证据路径均在计划中可定位；跨服务故障由 12.3 统一执行，计划内 capability 故障用例不得被其他通过项抵消。
3. 本审计**只**确认验收计划存在、冻结和一致；不证明 4.2-4.10、5.2-5.8、6.2-6.11、7.2-7.9、8.2-8.18、9.2-9.11、10.2-10.7、11.2-11.16 或 12.2-12.12 已实现或通过。最终验收须由未参与实现的新独立 Agent 按 12.11 执行。
4. 未提交、推送、归档、部署、重启/切换 live、清理或覆盖用户数据；未启动真实服务栈。

## 7. 证据入口

- 计划：[Identity](../../../../../../docs/engineering/openim-identity-acceptance-plan.md)、[Relationships](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[Groups](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[Conversations](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[Messages](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[Notifications](../../../../../../docs/engineering/openim-notifications-acceptance-plan.md)、[Object/Files](../../../../../../docs/engineering/openim-object-files-acceptance-plan.md)、[Client](../../../../../../docs/engineering/openim-client-acceptance-plan.md)。
- 冻结证据：[4.1](../../phase4/20261218-identity-contract/REPORT.md)、[5.1](../../phase5/20261218-relationships-contract/REPORT.md)、[6.1](../../phase6/20261218-groups-contract/REPORT.md)、[7.1](../../phase7/20261218-conversations-contract/REPORT.md)、[8.1](../../phase8/20261218-messages-contract/REPORT.md)、[9.1](../../phase9/20261218-notifications-contract/REPORT.md)、[10.1](../../phase10/20261218-object-files-contract/REPORT.md)、[11.1](../../phase11/20261218-client-contract/REPORT.md)。
- 脚本：[audit-acceptance-plans.js](scripts/audit-acceptance-plans.js)、[collect-openspec-progress.js](scripts/collect-openspec-progress.js)、[check-links.js](scripts/check-links.js)、[check-secrets.js](scripts/check-secrets.js)。
- 日志：[plan-audit.log](logs/plan-audit.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-progress.log](logs/openspec-progress.log)、[openspec-instructions-apply.json](logs/openspec-instructions-apply.json)、[link-check.log](logs/link-check.log)、[secret-scan.log](logs/secret-scan.log)、[git-revision.log](logs/git-revision.log)、[environment.log](logs/environment.log)。
- 文档：[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../README.md)。
