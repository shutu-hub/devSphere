# openim-im-parity Phase 0 依赖与基线对账报告

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；工作树保留既有未提交改动；未执行提交、推送、归档或生产操作。本报告正文记录至 2026-12-17 22:25；任务 1.3 的基线/备份/恢复验证于稍后完成，见 [BASELINE-BACKUP.md](BASELINE-BACKUP.md)。

对应变更：[openim-im-parity](../../../../../../openspec/changes/openim-im-parity/proposal.md)，Phase 0 任务 1.1–1.7（本报告正文审计 1.1、1.2、1.4、1.5、1.6、1.7；1.3 由补记完成）。证据范围、计划与后续工作见 [程序基线文档](../../../../../refactor/openim-im-parity-program.md) 与 [阶段验收计划骨架](../../../../openim-im-parity-acceptance-plan.md)。

## 0. 范围与结论

本报告记录 Phase 0 的依赖、任务和证据对账，不修改任何旧 change 的任务勾选，也不把任何旧自测/旧最终验收当作新范围的通过证据。当前结论：

- `im-openim-message-pipeline` 任务状态为 **2/60**，58 项未勾选；`docs/engineering/evidence/im-openim-message-pipeline/` 仅有 Apply 前基线报告，没有 apply/最终验收证据。
- 其他未完成 change 的任务/证据已分类对账；已有实现和自测报告保留为基线，但它们的未完成任务不因本变更被视为完成。
- v4→v5 受影响契约、测试和旧证据已建立失效清单（见 [EVIDENCE-INVALIDATION](EVIDENCE-INVALIDATION.md)）。
- 本变更的验收计划骨架和证据目录已建立。
- 任务 1.3（当前 PostgreSQL/Redis/NATS/MinIO 业务基线采集、迁移前备份和恢复验证）已完成，见 [BASELINE-BACKUP.md](BASELINE-BACKUP.md)；在它完成前未进行任何数据库迁移或破坏性数据操作。
- 本报告只读审计旧 change、不运行生产操作；没有把任何新能力标为完成或通过。
- 本轮勾选完成任务 1.1、1.2、1.4、1.5、1.6、1.7；任务 1.3 在补记中完成；Phase 0 任务 7/7 完成，本变更任务进度为 7/126（剩余 119 项）。

## 1. 任务 1.1：`im-openim-message-pipeline` 依赖审计

### 1.1 当前状态与证据路径

- 任务进度：`openspec list --json` 为 `completedTasks=2`、`totalTasks=60`、`status=in-progress`。
- 未完成任务：`openspec instructions apply --change im-openim-message-pipeline --json` 显示 58 项未勾选；逐项清单见 [IM-OPENIM-MESSAGE-PIPELINE-OPEN-TASKS.md](IM-OPENIM-MESSAGE-PIPELINE-OPEN-TASKS.md)。
- 证据：当前唯一证据文件为 [baseline/REPORT.md](../../../im-openim-message-pipeline/baseline/REPORT.md)（Apply 前基线，明确不是实现/验收通过声明）；`docs/engineering/evidence/im-openim-message-pipeline/` 下没有 apply 或最终验收报告。
- 旧最终验收 [wechat-im-parity final REPORT](../../../wechat-im-parity/final/20261217-final/REPORT.md) 属于旧消息链/旧范围，包含旧消息链和 sync v4 覆盖；不能作为新消息主链或本变更 v5 的证据。

### 1.2 未完成与替代范围

- 消息主链的服务端语义任务仍需在原 change 完成：发送接受、Redis 幂等/序号、JetStream 三阶段、Push、异步 PostgreSQL、读穿、故障/性能与独立验收均未建立 58 项对应的 apply 证据。
- 旧 v4 客户端/同步契约子集（旧任务 5.1–5.3、7.3、9.5、10.1–10.6、11.2、11.5、12.5 中的客户端/同步/证据部分）由本变更 [tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 的 2.1–2.8、3.8、8.18、11.16、12.10 等任务接管更新或重新验证；旧任务不标记为 v5 通过。
- 审计未发现需要立即上报的环境型硬阻断；但“未完成/无证据”本身是完成新目标前的实际缺口。先决工作顺序“完成任务 1.3 的基线与备份 → 再进入迁移/协议/功能实现”已满足前半段；当前可进入 2.x。
- 本次未修改 `im-openim-message-pipeline` 的 tasks/specs，也未把其任何任务标成完成。

## 2. 任务 1.2：其他既有变更对账

任务计数来自 2026-12-17 的 `openspec list --json`。下表的“已有证据”只说明文件存在，不代替当前变更的独立验收。

| 变更 | 任务进度 | 现有证据（可复核） | 对账分类与后续引用 |
|---|---:|---|---|
| `im-openim-message-pipeline` | 2/60 | [baseline](../../../im-openim-message-pipeline/baseline/REPORT.md) | 既有服务端相关实现/基线待验证；58 项未完成（见上）；v4 客户端/同步子集由本变更 2.x/3.8/8.18/11.16/12.10 替代；原任务保持未完成 |
| `g2-contacts-groups` | 30/37 | [collaboration](../../../wechat-im-parity/g2/collaboration/REPORT.md)、[web](../../../wechat-im-parity/g2/web/20261217-apply/REPORT.md) | 已有实现/自测证据，仍有 7 项未完成；关系与群能力由本变更 5.x/6.x 扩展、UI 由 11.5–11.6 扩展；既有隐私/好友门禁和旧任务不回改 |
| `im-files` | 3/58 | [files](../../../wechat-im-parity/im-files/files/REPORT.md)、[collaboration](../../../wechat-im-parity/im-files/collaboration/20261217-apply/REPORT.md) | 已有实现/自测证据，仍有 55 项未完成；Files API/引用/授权作为回归基线，由本变更 10.x 扩展、10.6 回归；旧任务不回改 |
| `im-stickers` | 0/42 | [files](../../../wechat-im-parity/im-stickers/files/REPORT.md)、[web](../../../wechat-im-parity/im-stickers/web/20261217-apply/REPORT.md) | 已有实现/自测证据；Sticker 是既有产品扩展，不属于 OpenIM 基线新增能力，保留为回归范围（10.6/11.x），不纳入 OpenIM 平行重写；旧任务不回改 |
| `im-conversation-pin` | 8/11 | [20261217 apply](../../../wechat-im-parity/pin/20261217-apply/REPORT.md)、[web blocked](../../../wechat-im-parity/pin/20261217-web-blocked/REPORT.md) | 已有实现/自测证据，仍有 3 项未完成；置顶语义保留并成为本变更 7.x 会话状态一部分；旧任务不回改 |
| `im-group-chat-layout` | 0/5 | [20261217 apply](../../../wechat-im-parity/group-chat-layout/20261217-apply/REPORT.md) | 已有 UI 自测/截图证据，5 项未完成；参考布局保留，新增 UI 由 11.x 扩展；旧任务不回改 |
| `im-no-foreign-keys` | 12/13 | [20261216 apply](../../../wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md) | 无外键基线继续作为全部新迁移的约束；剩余 1 项未完成，不由本变更自动补齐 |
| `bigint-snowflake-ids` | 23/36 | [20261216 apply](../../../bigint-snowflake-ids/20261216-apply/REPORT.md) | BIGINT Snowflake ID 基线继续使用；旧独立验收存在既有阻塞记录，仍需按新范围复核；原任务不回改 |
| `p1-core-acceptance` | 1/15 | [P1 core acceptance plan](../../../../p1-core-acceptance-plan.md)、`docs/engineering/evidence/p1/` | 历史 P1 验收任务，已被后续功能与旧最终验收延伸；新范围最终验收由本变更 12.11 接管，旧最终报告只作历史/回归背景 |

说明：

- 上表“已有实现/自测证据”的分类仅表示仓库中存在对应报告/产物，当前自测/有限范围最终验收不自动满足新 v5/全量验收；没有核对每一条旧任务是否已实际完成，因此不改变任何任务状态。
- 被本变更扩展的能力均有明确后续任务（5.x、6.x、7.x、8.x、9.x、10.x、11.x）；待替代项是旧 v4 客户端/同步契约及其旧验收（见 [EVIDENCE-INVALIDATION](EVIDENCE-INVALIDATION.md)）。
- 完整状态为 `complete` 的旧 change（例如若干 P1 S1–S6）不列入未完成对账；其历史证据同样不替代本变更新证据。

## 3. 任务 1.4、1.5、1.6：程序基线、协议替代与交叉引用

- 参考基线、8 个 capability 与 OpenIM 模块的映射已固化到 [openim-im-parity-program.md](../../../../../refactor/openim-im-parity-program.md)；固定提交为 `a101d85ec16cc21bec60005169725adc1ae5649a` 和 protocol `v0.0.73-alpha.20`/`1a91e17bd182dd97e0229c0798f5428dfe2cd2ed`。
- v4→v5 受影响契约、旧 v4 测试、旧证据与替代任务见 [EVIDENCE-INVALIDATION](EVIDENCE-INVALIDATION.md)；该清单覆盖旧消息主链 change 的 v4 客户端/同步规格、旧验收计划、WS/sync 测试夹具与历史最终证据。
- 交叉引用与负责人：本变更规格/设计/实现与旧 change 的 v4 契约变更由 **Lead** 负责；最终独立验收由未参与实现的新 Agent 负责。旧 `im-openim-message-pipeline` 的服务端语义任务继续在该 change 内完成；本变更 2.x 只接管 v4 客户端/同步契约更新，3.8/8.18 更新被扩展的旧规格；不重复实现第二套消息主链。
- 本报告未修改旧 change 的规格、设计或任务状态。

## 4. 任务 1.7：验收计划与证据目录

- 逐 capability 验收计划骨架：[openim-im-parity-acceptance-plan.md](../../../../openim-im-parity-acceptance-plan.md)。
- 证据目录：[openim-im-parity evidence](../../README.md)，本阶段证据位于 `docs/engineering/evidence/openim-im-parity/phase0/20261217/`。
- 计划明确真实 PostgreSQL/Redis/NATS JetStream/MinIO/Identity/Files/Gateway/Notifications/打包 Electron、独立验收、外部条件 blocked，以及旧证据不能替代新证据；定量门槛在各阶段 Apply 前冻结。

## 5. 待完成项与门禁

- **任务 1.3 已完成**：当前业务基线、迁移前备份和恢复验证见 [BASELINE-BACKUP.md](BASELINE-BACKUP.md)（备份位于 WSL `/root/syncwave-backups/20261217-openim-im-parity-pre`，备份校验与恢复计数均通过）。现有 [旧 baseline](../../../im-openim-message-pipeline/baseline/REPORT.md) 是旧消息链切换前基线，不能替代当前备份。真实 schema 迁移/回填/回滚演练仍属任务 12.7，任务 3.1、4.2、5.2、6.2、7.2、8.8、9.2、10.2 等实施前须按各自迁移范围更新基线/备份。
- 尚未开始任何 v5 协议或新 capability 的实现；本轮无业务代码、迁移、服务启停、数据修改、提交或推送操作。
- 验收计划目前是骨架，不含已冻结的阶段量化门槛；由各 capability 的实现前任务补全。

## 6. 验证与证据路径

- 生成旧 change 未完成任务附录：只读运行 `openspec instructions apply --change im-openim-message-pipeline --json`，结果 58 项未完成，完整内容见 [IM-OPENIM-MESSAGE-PIPELINE-OPEN-TASKS.md](IM-OPENIM-MESSAGE-PIPELINE-OPEN-TASKS.md)。
- 收集任务进度：只读运行 `openspec list --json`，上文表内计数为采集值。
- 本变更工件校验：`openspec validate openim-im-parity --strict`，完整命令与链接检查记录见 [VALIDATION.md](VALIDATION.md)；本报告不改变规格。
- 文档交叉引用由程序基线文档、失效清单和本报告互相链接；后续变更前应重跑 OpenSpec 校验和链接检查。
- 本轮证据只证明依赖审计文档/清单存在，不证明任何新消息链、新协议或新 IM 能力已实现或通过。
