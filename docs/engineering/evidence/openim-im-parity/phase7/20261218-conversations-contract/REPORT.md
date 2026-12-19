# openim-im-parity Phase 7：会话契约/迁移与验收计划冻结（任务 7.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 7.1。状态：**7.1 契约、迁移计划与验收计划已冻结；仅文档/计划验证，7.2-7.9 尚未实现，不是通过声明**。本轮无生产代码、无迁移文件、无数据库应用、无 mock、无 live 重启/切换；未提交、未推送、未归档、未部署。

关联：[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-conversations/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 冻结内容

- [openim-conversations-contract.md](../../../../../../docs/engineering/openim-conversations-contract.md)：冻结 18 个公开/内部 HTTP 端点、ConversationView 字段、规范排序、分页/全量/IDs/增量集合、设置/已读/批量/清除/隐藏/保留/销毁语义、内部 owner/推送候选、迁移 0011 计划和错误/权限/失败边界。唯一会话身份是 `room_id`；用户状态只在 `room_members` 扩展，不建第二成员表。
- [openim-conversations-acceptance-plan.md](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)：覆盖 OpenSpec `openim-conversations` 的 6 Requirement / 16 Scenario，定义 22 个 `CONV-*` 用例（迁移、认证、兼容退休、失败、视图/排序/分页/增量、设置、批量、已读、未读、清除、隐藏、销毁、内部读取、推送/通知、同步、性能、UI）及证据/预算/退出条件。用例均为计划，未执行。
- 决定要点：
  - 最终公开会话入口是 `/v1/conversations`；现有 `/v1/rooms/{room_id}/pin`、`/v1/rooms/{room_id}/read` 和 `/v1/rooms` 的用户会话字段由 7.3-7.5 退休，不保留双写/第二字段版本。
  - 迁移 `0011_openim_conversations.sql` 只扩展 `room_members`（`recv_msg_opt,attached_info,is_private_chat,ex,is_msg_destruct,msg_destruct_time,latest_msg_destruct_time,min_seq,hidden,hidden_through_seq` 等），保留既有 pinned/preferences_version/last_read_seq/join_seq/epoch；不新增存储 `group_at_type/unread_count/max_seq/latest_message`。
  - `preferences_version` 扩展为成员会话状态版本；用户状态实际变化复用用户级 `user_control_events`（新增 `conversation.changed`）作增量日志，无新增表/索引；`/v1/sync` v5 接入仍归 7.9。
  - `min_seq` 为排他下界、`max_seq` 为包含上界；未读、群 @、latest_message 从真实消息/Options 派生；保留窗口开启时为 1 秒-30 天（0..2592000 秒，0 表示关闭）且只推进本用户可见下界，不物理删除共享消息；`BurnDuration` 在 OpenIM 基线无消费路径，不伪造公开行为。
  - `recv_msg_opt=0/1/2`、`is_private_chat` 仅 direct、`hidden` 与持久新消息恢复、批量/按用户更新、服务 allowlist 的内部 owner/离线候选及 Identity 全局接收叠加均已写入契约。
- 同步更新：[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)（会话章节链接/临时入口说明）、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)（契约索引行与 D5 派生状态澄清）、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)（7.1 勾选）、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)（§3.33）、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)（Phase 7 行）。

### 1.1 OpenIM 源码 / 现有规格对照

对照本地 OpenIM 源码 `research/repos/open-im-server`（提交 `a101d85ec16cc21bec60005169725adc1ae5649a`）：`pkg/common/storage/model/conversation.go` 的 `recv_msg_opt,is_pinned,is_private_chat,burn_duration,group_at_type,attached_info,ex,max_seq,min_seq,is_msg_destruct,msg_destruct_time,latest_msg_destruct_time` 字段被逐项映射；`internal/rpc/conversation/sync.go` 的 `GetIncrementalConversation` 版本日志与 `internal/rpc/conversation/conversation.go` 的 `GetOwnerConversation`、`UpdateConversationsByUser`、`ClearUserConversationMsg`、`GetConversationOfflinePushUserIDs`、`GetNotNotifyConversationIDs`、`GetPinnedConversationIDs` 等语义被映射为本文的 owner/增量/清除/内部集合读取与 `update-all`；`internal/rpc/msg/send.go` 的群 @ 状态更新被映射为从消息事实派生的 `group_at_type`。有意差异已写入契约：Syncwave 使用 `room_id` 而非 OpenIM conversationID；复用用户级 `user_control_events` 作增量日志（OpenIM 为独立版本日志）；未消费的 `BurnDuration` 不暴露假行为；`is_private_chat` 按用户且仅 direct 保存、不复制对端（避免违反“只改本人状态”）；旧 room pin/read 切片列在 7.4/7.5 退休。规格侧以 `openim-conversations` 的 6 Requirement/16 Scenario 和验收计划的 22 个 CONV-* 用例逐项覆盖（见 checker）。

## 2. 验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| 契约覆盖计数 | 18 端点、6 Requirement/16 Scenario、22 个唯一 `CONV-*` 用例；设置/已读/全量/增量/清除/隐藏/销毁等要求均有对应计划用例 | [check-conversation-contract-evidence.js](logs/check-conversation-contract-evidence.js)、[contract-evidence-check.log](logs/contract-evidence-check.log) |
| 证据一致性检查 | **13/13**；契约/计划/规格计数、设计索引、OpenSpec 任务/校验、无迁移/代码、链接一致性全部通过 | [contract-evidence-check.log](logs/contract-evidence-check.log) |
| 冻结范围边界 | 契约只写计划，无 `0011` 迁移文件；targeted worktree 只有 docs/openspec 文档改动；7.2-7.9 在 tasks 仍为未勾选 | 同上检查日志；[worktree-status.log](logs/worktree-status.log) |
| OpenSpec | 两个 change strict valid；进度 **47/126**（remaining 79，task_id=54 done=true，7.1 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| 文档一致性 | contract/design 的行内契约索引和派生状态说明一致；契约/验收计划/整体计划相互链接 | 文档检查见 checker |
| Markdown 相对链接 | 2084 条全部存在（83 个文件） | [links-check.log](logs/links-check.log) |
| Git / 工作树 / 证据清单 | 分支/HEAD、目标文件状态与 SHA-256 清单 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 3. 限制与边界

- 7.2-7.9 均未实现：0011 迁移未创建/未应用，会话读面、设置、已读、清除/隐藏、保留清理、owner/推送候选、`/v1/sync` v5 会话片段、真实推送/通知路径、UI/Electron 和性能验证均未执行；本报告只验证契约/计划与文档覆盖，不能作为这些功能或最终独立验收的通过证据。
- 7.1 的契约冻结规则采用了显式的最终形态决定（移除旧 room pin/read、字段移到 conversations、用户状态复用 change log、派生未读/群 @/max/latest、30 日保留上限、`BurnDuration` 不暴露）；后续实现如发现设计问题，必须先更新设计/契约/验收计划并重新冻结，不能用旧端点/旧 token/旧字段或 mock 绕过。
- 7.8/7.9 的 Notifications/Realtime Gateway/Web/Electron 依赖在计划中列为后续/blocked 检查；7.7 搜索/文件路径的可见性清理需与 8.x/10.x 联动，当前未把这些未实现项写成通过。内部 owner 端点接受服务 allowlist 的设计还需在真实实现任务中验证，当前仅为契约。
- 本轮只做真实文档/OpenSpec/链接/哈希验证，无运行时 mock 或固定成功；未重启/切换 live；未提交/推送/归档/部署。未来独立验收应由未参与实现的新 Agent 复核。

## 4. 主要文件

- [会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-conversations/spec.md)
- [OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[整体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)
