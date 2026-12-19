# openim-im-parity Phase 3：消息 Options、服务端安全重算与处置矩阵（任务 3.2）

日期：2026-12-17（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 3.2。状态：**任务 3.2 完成**（Options/处置定义、服务端重算函数、真实 OpenIM 客户端组合矩阵及分类单元测试完成）。本任务只冻结和实现分类器，不接入运行中的消息接受/事件/Push/Persist 或 v5 Gateway；真实 v5/依赖端到端矩阵由任务 3.9/8.17 完成，任务 2.3 仍未完成。

## 1. 依据与关键规则

- 服务端基线：`openimsdk/open-im-server` `a101d85ec16cc21bec60005169725adc1ae5649a`；协议 `v0.0.73-alpha.20`；真实客户端组合参考：`openimsdk/openim-sdk-core` `5c9670c7fe9a2d5993f5ef6964852d391470f40f`。
- OpenIM 的 Options 是布尔 map；`Options.Is(key)`/`GetSwitchFromOptions` 在键缺失或值为 true 时返回 true。常规 SDK 发送从空 map 开始，只在 isOnlineOnly、typing、私聊等场景显式写 false；因此普通用户消息的有效值为 11 个键全 true。Syncwave 必须在 v5 事件中显式写出这些有效值，不能把 OpenIM 的“缺失即 true”误当成 false。
- 真实客户端组合与服务端调整依据：SDK `sendMessageToServer` 的 isOnlineOnly 分支（`history/persistent/senderSync/conversationUpdate/senderConversationUpdate/unreadCount/offlinePush` 置 false）、SDK typing 分支（同一组七个 false）、SDK 私聊 `isNotPrivate=false`、服务端 `verify.go` 的 Typing 覆盖、`internal/api/msg.go` 的 `NotOfflinePush`；通知从 `msgprocessor.NewOptions()` 出发，由 `GetOptionsByNotification` 按 send message/reliability/offline push 策略调整。完整来源链接、键表和处置语义见 [Options/处置契约](../../../../openim-message-options-disposition-contract.md)。

## 2. 本轮交付

- 新增 [OpenIM 消息 Options 与处置分类契约](../../../../openim-message-options-disposition-contract.md)：11 个有效键、客户端仅允许 `is_online_only`/`not_offline_push`、服务端按普通/Typing/Stream、会话私聊标记和服务端通知策略重算、四类处置桶与后续接线边界。
- 新增 [message_options.rs](../../../../../../syncwave-rust/services/collaboration/src/message_options.rs)，并在 [lib.rs](../../../../../../syncwave-rust/services/collaboration/src/lib.rs) 导出：严格 11 键 serde `MessageOptions`、仅两字段的 `ClientMessageFlags`、`UserMessageKind`、`NotificationPolicy`、`NotificationReliability`、`MessageBucket`、`MessageOptionRejection`。Stream + `is_online_only=true` 返回 `invalid_option`/`stream_requires_persistence`。
- 新增 [message_options_matrix.json](../../../../../../syncwave-rust/tests/fixture/message_options_matrix.json)：24 个真实 OpenIM 客户端组合（normal/typing/stream × `is_online_only`/`not_offline_push` × 服务端 private_chat 上下文）与 8 个通知策略组合；每条给出完整 11 键和四桶，4 个非法 Stream 组合断言错误。客户端组合、私聊和通知派生值均来自上述 SDK/Server 源码提交。
- 更新任务 3.2 勾选、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、[证据索引](../../README.md) 和 [程序协调文档](../../../../../../docs/refactor/openim-im-parity-program.md) 的说明。
- 本任务没有新迁移、没有修改 0008 迁移、没有应用当前业务库迁移、没有启动/切换服务。新列和旧消息的应用层使用仍属于任务 3.3–3.6。

## 3. 验证

环境：WSL `Ubuntu-22.04`、固定 Rust 镜像 digest、真实本地 env 文件注入（仅用于容器配置，未输出凭据）；本轮是无外部服务的纯分类单元测试。命令均由 `syncwave-rust` 目录执行。

| 检查 | 结果 | 原始日志 |
|---|---|---|
| `cargo test -p syncwave-collaboration --lib message_options --locked` | **7/7** 通过；退出码 0 | [message-options-tests.log](logs/message-options-tests.log) |
| `cargo test -p syncwave-collaboration --lib --locked` | **35/35** 通过；退出码 0（覆盖新增 7 个与既有 28 个 lib 测试） | [collaboration-lib-tests.log](logs/collaboration-lib-tests.log) |
| `rustfmt --edition 2021 --check services/collaboration/src/message_options.rs` | 通过；退出码 0（本轮新增文件） | [rustfmt-changed-files.log](logs/rustfmt-changed-files.log) |
| `cargo fmt -p syncwave-collaboration -- --check` | **失败**：多个未修改的既有文件存在既有格式差异（本轮新增文件 `message_options.rs` 已不在日志差异中） | [rustfmt-collaboration.log](logs/rustfmt-collaboration.log) |
| `cargo clippy -p syncwave-collaboration --lib --locked -- -D warnings` | **失败**：16 个既有 lib 错误（`too_many_arguments`、`needless_borrows_for_generic_args`、`question_mark`、`never_loop`），均不在 `message_options.rs` | [cargo-clippy-collaboration.log](logs/cargo-clippy-collaboration.log) |
| 同一 clippy 命令显式 `-A` 上述四个既有 lint | 通过；退出码 0，确认新模块没有新增 lint | [cargo-clippy-collaboration-with-existing-allows.log](logs/cargo-clippy-collaboration-with-existing-allows.log) |
| `openspec validate openim-im-parity --strict` | 通过（`Change 'openim-im-parity' is valid`）；退出码 0 | [openspec-validate.log](logs/openspec-validate.log) |
| `openspec instructions apply --change openim-im-parity --json` | 退出码 0；进度 **11/126 完成，115 剩余**，state=ready；任务 3.2 已勾选 | [openspec-instructions-apply.json](logs/openspec-instructions-apply.json) |
| Markdown 相对链接检查（纳入本轮新增/更新文档） | **214/214** 条相对链接存在，14 个文档；退出码 0 | [links-check.log](logs/links-check.log) |

分类矩阵的覆盖结果（测试直接断言，不是从文档抄派生）：24 个客户端用例全部唯一、4 个非法用例；8 个通知策略组合全部唯一；每个有效用例的 11 个布尔值和 bucket 与冻结 fixture 完全一致；客户端 flag 类型的未知字段（含伪造 `options`）被拒绝；Options 对象必须包含精确的 11 键。普通消息的缺失键有效值、Typing 强制 ephemeral、通知的 reliability/send_message/offline_push 行为均有独立断言。

本轮工作树文件哈希见 [artifact-sha256.txt](logs/artifact-sha256.txt)。

## 4. 未完成/限制

- **运行路径未接入**：当前代码没有在 3.3 消息接受、3.4 内部事件/to_redis、3.5 Push、3.6 持久化中使用分类器；`messages.options` 列和旧消息仍没有新 Options 数据；v5 客户端的客户端 flags 解析/帧输出在 2.3 仍未接入。真实 v5 端到端矩阵及 P50/P95/P99 属于任务 3.9/8.17，不能用本报告的单元矩阵代替。
- **内容类型边界**：本任务冻结 normal/typing/stream 与通知策略；具体内容类型 token、`CustomNotTriggerConversation`/`CustomOnlineOnly` 等特殊类型在 8.1 映射到本分类器时必须补矩阵，不能按内容类型猜测。OpenIM 的 Revoke/HasReadReceipt 内部 Options 覆盖留待 8.1/8.x（v5 中以独立更新/已读事件表达）。
- **通知副本语义**：OpenIM 在 `is_send_msg=true` 时另产生 storage message 副本，并清原通知的 offline/unread；本任务只固定通知 Options，副本行为留给任务 8.3/9.x，接入时必须显式对齐或由规格变更确认。
- **迁移与持久化**：任务 3.1 的 0008 迁移仍按上一轮证据尚未应用到当前业务库；本轮没有修改数据库或运行迁移测试。0008 的应用、备份/迁移窗口与 root cause 处理仍由后续 3.3/3.6 等任务完成。
- **既有质量基线**：包级 rustfmt 与严格 clippy 的失败均为既有文件问题；本轮只保证新增文件和新增代码格式/无新增 lint，不清理或提交这些既有差异。
- 任务 2.3 仍未完成（依赖 3.1–3.6、4.7、8.11–8.13）；未提交、未推送、未归档、未生产部署。

## 5. 结论

任务 3.2 的 Options 允许集合、服务器安全重算和处置分类已按 OpenIM 源码语义冻结并实现。24 个客户端组合 + 8 个通知组合矩阵与 11 键处置测试全部通过；这完成了分类器与真实客户端输入组合的验证，不构成真实 v5 网络端到端、业务库迁移或任务 2.3 完成声明。后续按 3.3→3.4→3.5→3.6 与 2.3、3.9/8.17 接入并验证真实链路。
