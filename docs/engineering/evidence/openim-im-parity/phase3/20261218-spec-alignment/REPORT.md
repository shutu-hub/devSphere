# openim-im-parity Phase 3：旧消息主链规格、设计与验收对齐（任务 3.8）

日期：2026-12-18（Asia/Shanghai；原始日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.8。状态：**任务 3.8 的规格/设计/验收文档对齐与校验完成**。本轮没有修改业务代码、数据库、NATS/Redis/PostgreSQL 数据或运行中容器，也没有执行 live 切换、提交、推送、归档或生产部署；不是旧消息主链的最终验收或 v5 交付完成声明。

## 1. 本轮变更

- [message-delivery-pipeline spec](../../../../../../openspec/changes/im-openim-message-pipeline/specs/message-delivery-pipeline/spec.md)：保持原有 9 条 requirement 并更新内容，新增“服务端 Options 分类与持久/临时处置”和“内部消息事件格式版本与双版本解码”；明确历史/持久消息继续走序号/缓存/Push/Persist，临时/仅在线消息只在 `to_push` 产生 `message.ephemeral`，不分配序号、不写缓存/历史/搜索/未读/PostgreSQL；补充 v1/v2 请求指纹、v1/v2 内部事件、64 KiB 内容上限、metadata/11 Options、search task 意图及向非历史 Options 的 DLQ 边界。
- [message-client-contract spec](../../../../../../openspec/changes/im-openim-message-pipeline/specs/message-client-contract/spec.md)：将原 7 条 v4 requirement 对齐为 9 条 v5 requirement；保留原队列接受、无 `room_seq`、无 `message.persisted`、待发核对、序号缺口、同步/历史合并、已读/撤回语义，新增“v5 发送 metadata、服务端 Options 与幂等”和“临时/仅在线消息的客户端边界”，补充 v5 `message.created` 含 metadata、无序号/无版本 `message.ephemeral`、`/v1/sync` v5 目标与 v3/v4 旧本地待发兼容边界。
- [message-feature-integration spec](../../../../../../openspec/changes/im-openim-message-pipeline/specs/message-feature-integration/spec.md)：保留原 8 条 requirement 标题和权限/文件/撤回/已读/读穿/回归语义；将 metadata/@/11 Options、64 KiB 内容、v2 指纹和服务端重算加入入队前校验；把文件读穿/确认、撤回、已读、序可见性与历史/同步限定在历史/持久消息，临时消息不进入这些事实；文件/Sticker 临时消息的完整 Files 生命周期明确留给 openim-im-parity 8.1/8.2/10.5。
- [旧 design](../../../../../../openspec/changes/im-openim-message-pipeline/design.md)：增加“扩展对齐”章节、当前扩展事实、旧断言到当前合同的映射和所有权边界；更新 D2–D8、D10、权限/可见性、失败矩阵、风险、迁移/回退边界与 Acceptance Baseline（D1/D9 保留）；保留原服务的接受、Redis 幂等/序号、JetStream 分阶段和异步 PostgreSQL 语义。
- [旧验收计划](../../../../openim-message-pipeline-acceptance-plan.md)：将范围、需求映射、可执行场景和客户端/同步场景更新为 v5、Options/metadata、临时/ephemeral 与内部事件双版本；新增 `OPT-01`、`EPHEM-01`、`EVT-01`、`PERSIST-03`、`PUSH-04`、`CLIENT-05`、`CLIENT-06`、`PERF-F` 场景并使所有 requirement 有场景映射；原性能、并发、失败注入和独立验收预算未降低。
- 旧 `proposal.md` 与 `tasks.md` 未改动（字节级哈希保持一致），其中 v4 断言保留为历史；旧 v4 客户端/同步任务的替代关系由 [EVIDENCE-INVALIDATION](../../phase0/20261217/EVIDENCE-INVALIDATION.md) 与旧 design 的扩展对齐说明。未把任何旧 v4 任务勾选为 v5 通过。
- 本轮无新增数据库迁移、无 NATS/stream/consumer 拓扑变化、无代码/测试文件变更；未重启或切换 live 服务/NATS。任务 3.8 只是把旧 change 的规格/设计/验收对齐到任务 3.1–3.7 与 v5 契约已确认的事实，并将尚未实现项明确留在后续任务。

## 2. 规格、实现与测试一致性

- **需求到验收映射自动核对**：[check-message-spec-alignment.js](logs/check-message-spec-alignment.js) 从三个 capability spec 读取 `### Requirement:` 标题，与旧验收计划第 3 节的三张映射表逐字比较，并检查每个验证代码在第 4 节有定义。结果：28 个 requirement、28 行映射、42 个场景代码、102 次 requirement→场景引用，`all_requirements_mapped=true`、退出码 0；日志见 [spec-alignment-check.log](logs/spec-alignment-check.log)。
- **旧/新 requirement 对照**：[old-new-requirement-titles.log](logs/old-new-requirement-titles.log) 记录三组旧/新标题（old/new 分别为 7/9、9/11、8/8）；旧 24 条 requirement 全部保留在同一审计日志中，其中 v4→v5 的必要替换和 4 条新增 requirement 明确可查，未静默删除。完整旧/新正文差异见 [old-to-aligned.diff](logs/old-to-aligned.diff)。
- **旧断言保留审计**：[old-artifacts-audit.log](logs/old-artifacts-audit.log) 显示 `proposal.md` 与 `tasks.md` 字节未变，`design.md`、三个 spec 与旧验收计划为有意更新；原 v4 提案/任务和 `EVIDENCE-INVALIDATION` 仍可作为历史对照。
- **当前实现/测试证据（组件级，不是本计划最终验收）**：
  - [任务 3.1 schema/0008](../20261217/REPORT.md)、[3.2 Options 矩阵](../20261217-options/REPORT.md)、[3.3 metadata/请求指纹](../20261218-metadata-acceptance/REPORT.md)：支持 spec 中的 metadata/11 Options、服务端重算、内容上限与 v1/v2 兼容要求。
  - [任务 3.4 dispatch](../20261218-dispatch/REPORT.md)、[3.5 Push/E2E](../20261218-push-ephemeral/REPORT.md)、[3.6 persist](../20261218-msgpersist/REPORT.md)：支持 `message.ephemeral` 终点、v5 消息帧、metadata/Options 校验、非历史持久 DLQ、search task 意图和 Files 持久文件生命周期要求。
  - [任务 3.7 event cutover](../20261218-event-cutover/REPORT.md) 与 [WS v5 契约](../../../../openim-ws-v5-protocol-contract.md)、[phase1 Gateway v5](../../phase1/20261217-ws-v5-gateway/REPORT.md)：支持内部事件 schema v1/v2 双版本、切换顺序和 v5 协议已实现部分的约束。
  - 本轮在当前同一 HEAD/工作树上重跑：Collaboration 单元测试 53/53、Realtime 单元测试 76/76（含 v5 契约向量检查）、任务 3.4 dispatch 集成 1/1、任务 3.7 event cutover 集成 1/1；日志见 [collaboration-unit-tests.log](logs/collaboration-unit-tests.log)、[realtime-unit-tests.log](logs/realtime-unit-tests.log)、[regression-message-dispatch.log](logs/regression-message-dispatch.log)、[regression-message-event-cutover.log](logs/regression-message-event-cutover.log)。这些是当前规格所引用实现测试的复验，不替代本计划的最终独立验收。
- **仍未实现/未验证的边界保持明示**：完整 v5 `message.send`/客户端/同步/Web/Electron（2.3–2.8/11.x）、完整 v5 端到端与性能（3.9/12.10）、搜索投影/API 与流式（8.8/8.11–8.15/8.18）、临时文件消息生命周期（8.1/8.2/10.5）、live 切换均未完成。旧验收计划的前置条件和最终独立验收因此仍不满足；本对齐报告不以组件级证据补齐这些门禁。

## 3. 校验

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `openspec validate im-openim-message-pipeline --strict` | 通过；退出码 0 | [openspec-validate-old.log](logs/openspec-validate-old.log) |
| `openspec validate openim-im-parity --strict` | 通过；退出码 0 | [openspec-validate-new.log](logs/openspec-validate-new.log) |
| 旧规格→旧验收计划 requirement/场景映射检查 | 通过；28 requirements、42 scenario codes、102 references，退出码 0 | [spec-alignment-check.log](logs/spec-alignment-check.log) |
| `cargo test -p syncwave-collaboration --lib --locked` | **53/53** 通过；退出码 0；0.01s | [collaboration-unit-tests.log](logs/collaboration-unit-tests.log) |
| `cargo test -p syncwave-realtime --lib --locked` | **76/76** 通过；退出码 0；0.10s | [realtime-unit-tests.log](logs/realtime-unit-tests.log) |
| 任务 3.4 `message_dispatch_integration` 回归 | **1/1** 通过；退出码 0；9.90s | [regression-message-dispatch.log](logs/regression-message-dispatch.log) |
| 任务 3.7 `message_event_cutover_integration`（`--ignored`）回归 | **1/1** 通过；退出码 0；4.31s | [regression-message-event-cutover.log](logs/regression-message-event-cutover.log) |
| `openspec instructions apply --change openim-im-parity`（任务状态） | 任务 3.8 已勾选；进度 **17/126**（剩余 109，state=ready） | [openspec-progress.log](logs/openspec-progress.log)、[apply JSON](logs/openspec-instructions-apply.json) |
| Markdown 相对链接检查（含旧/新 change、对齐证据、文档与 README） | 通过；退出码 0；计数见日志 | [links-check.log](logs/links-check.log)（脚本：[check-links.js](logs/check-links.js)） |
| 旧提案/任务字节保持不变、旧/新正文差异与 requirement 标题审计 | 通过；提案与任务 unchanged，其他 5 个旧工件 changed；旧断言与差异可查 | [old-artifacts-audit.log](logs/old-artifacts-audit.log)、[old-new-requirement-titles.log](logs/old-new-requirement-titles.log)、[old-to-aligned.diff](logs/old-to-aligned.diff) |

## 4. 旧断言不被静默删除的处理

- 旧 `proposal.md`/`tasks.md` 保持原 v4 内容与勾选状态；v4 失效/替代规则已在 [EVIDENCE-INVALIDATION](../../phase0/20261217/EVIDENCE-INVALIDATION.md) 中登记。旧 spec 的正文差异和旧/新 requirement 标题均保存在本证据目录，未把 v4 通过项改写成 v5 通过。
- 历史/持久消息的原有“最终获得序号、进入 Push/Persist、无序号不丢消息”断言保留；只把“所有已接受消息最终持久化”的 blanket 断言按 3.2/3.4 的处置合同拆成“历史/持久消息继续持久化、临时消息到在线终点”，并新增临时终点的失败/DLQ 与客户端边界。
- 旧 v4 的队列接受、无 `room_seq`、无 `message.persisted`、待发核对、序号缺口、`/v1/sync` 恢复、撤回/已读兼容等断言没有删除，而是按 v5 契约更新；完整 v5 客户端/同步与 v5 证据尚未完成的部分在旧验收计划前置条件和未完成项中保留。
- 旧 v4 任务不标记为 v5 完成；本报告不改变旧 change 的任务勾选，也不将旧 v4 最终证据当作 v5 通过。

## 5. 未完成/限制

- **最终验收未执行**：旧验收计划仍未通过；本任务只完成规格/设计/验收的对齐和当前组件级测试复验，不是旧消息主链或整个 openim-im-parity 目标的最终验收。
- **v5 客户端/同步未完成**：完整 `message.send` metadata 路径、`/v1/sync` v5、Web/Electron 客户端与真实 v5 客户端证据仍由 openim-im-parity 2.3–2.8/11.x 承担；任务 3.8 的规格已描述目标与边界，不声明实现完成。
- **后续扩展**：搜索投影/API、流式消息、全部消息内容类型、临时文件/Sticker 生命周期与离线通知分别由 openim-im-parity 8.x/9.x/10.5 后续任务定义和验收；旧 change 的规格与计划不替代这些能力。
- **未重跑的历史/后续测试**：任务 3.3 的 metadata 集成测试依赖 live 旧消费者，不能按当前 producer v2 在 live 切换前重跑；完整 v5 客户端、真实 v5 Gateway/WebSocket 跨进程、搜索/流式和最终独立验收分别按后续任务重跑。本报告引用其既有组件证据但明确其非最终结论。
- **旧 Rust 集成套件的存量断言**：`room_message_integration.rs`/`files_integration.rs` 等旧套件仍含同步 ACK/`room_seq` 期望，本轮按任务范围不修改测试代码，也不把它们当作当前异步/v5 规格的通过证据；已在旧验收计划第 7 节登记，后续 3.9/旧 change 剩余任务须显式改写并保留旧断言追溯，不能删除测试求绿。
- **运行态**：没有重启/切换 live 服务或 live NATS；没有数据库迁移、没有提交/推送/归档/生产部署。当前代码与测试之外的任何运行态 schema/服务版本不由本报告声明已切换。

## 6. 结论

任务 3.8 的范围——更新 `im-openim-message-pipeline` 中被任务 3.1–3.7 与 v5 契约扩展的规格/设计/验收，使持久与临时/ephemeral、v5 客户端、消息 Options/metadata 的边界明确，且旧断言可追溯、不静默删除——已完成并通过双 OpenSpec strict、需求/场景映射、当前单元/组件回归和链接检查。完整的 v5 客户端/同步、后续能力与最终独立验收仍未完成；旧任务/提案保持历史，live 未切换。

本轮涉及的旧/新 OpenSpec 工件、对齐文档、旧/新差异、脚本、测试/校验日志和证据报告的 SHA-256 清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。
