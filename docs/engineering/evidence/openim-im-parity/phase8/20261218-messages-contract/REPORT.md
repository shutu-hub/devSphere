# openim-im-parity Phase 8：消息内容类型、Options、操作、搜索与流式契约冻结（任务 8.1）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.1。状态：**8.1 契约与验收计划已冻结；8.2-8.18 未实现。** 本轮未改 Rust/DB/NATS/Redis/Web 代码，未新增迁移；未提交/推送/归档/部署，未重启或切换 live，未使用 mock。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[Options 契约](../../../../../../docs/engineering/openim-message-options-disposition-contract.md)、[WS v5 契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[OpenSpec openim-messages](../../../../../../openspec/changes/openim-im-parity/specs/openim-messages/spec.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 本轮交付

- 新增 [消息能力契约](../../../../../../docs/engineering/openim-messages-contract.md)：按 OpenIM `open-im-server` 提交 `a101d85ec16cc21bec60005169725adc1ae5649a`、protocol `v0.0.73-alpha.20` 冻结：
  - 最终 content_type token 注册表（Text/图片/语音/视频/文件/@/合并/卡片/位置/自定义/Typing/引用/高级/Markdown/不触发会话/仅在线/回应修饰与删除/Stream/业务通知）及 `sticker` 扩展；
  - 11 键 Options/内容类强制覆盖、通知副本规则、`senderNotificationPush` 不发送说明；
  - 单条/批量/业务通知/发送结果/服务器时间/历史/最新序号/by-seq/已读/撤回/用户删除/管理员物理删除/清除/搜索/流式端点，HTTP/WS 错误码；
  - 搜索关键字/类型/时间/会话过滤、游标排序、权限与索引失败语义；流式 10 分钟活动截止、初始/终态信封、追加位置/幂等/结束状态和终态持久化边界；
  - 8 个 capability 与全部相关 OpenIM 消息/通知码的归属映射，以及内部 `Revoke`/`HasReadReceipt`/推送类别/系统通知的不可发送边界。
- 新增 [消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)：7 个 spec Requirement 到 MSG-REG/OPT/SEND/BATCH/BIZ/PULL/READ/DEL/DELETE/SEARCH/STREAM/FAIL/PERF/E2E 场景映射，并覆盖 8.2-8.18 的内容类型、批量/业务通知、读取/已读、撤回/删除/清除、搜索/重建、流式/重试、故障/性能/完整矩阵与规格收口。
- 同步更新 [Options 契约](../../../../../../docs/engineering/openim-message-options-disposition-contract.md) 与 [WS v5 契约](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md) 对任务 8.1 的引用、非法内容类型/内容错误码说明和流式 HTTP 端点引用。
- 更新的计划/索引：[总体验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md) §3.39、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[Collaboration README](../../../../../../syncwave-rust/services/collaboration/README.md)、OpenSpec design 新增 `openim-messages` 行并勾选 8.1。
- 未改任何 Rust 源码/迁移/数据库/Redis/NATS/Web；没有 mock/替身或运行测试。8.2-8.18 的实现、真实依赖、故障/性能/完整矩阵/独立验收仍待。

## 2. 真实来源与核对范围

- 本地 OpenIM 源码基线 `research/repos/open-im-server` 与 protocol 标签 `v0.0.73-alpha.20`；内容类型常量从协议 `constant/constant.go` 核对（101-143、200-203、1000..5000 通知、2001 业务通知），Options 键从固定服务端 `pkg/msgprocessor/options.go` 核对（11 个实际键；`senderNotificationPush` 只有 protocol 常量、无生产/消费分支）。
- 8.1 只进行契约/计划/OpenSpec/链接/工作树范围/8 capability 覆盖和来源核对，不把文档检查写成 8.2-8.18 的实现或运行验收；任务 3.9 的既有部分 E2E 只作历史基线，不替代 8.2 全部类型/8.3 批量业务通知/8.8-8.9 搜索/8.11-8.15 流式。

## 3. 检查结果

| 检查 | 结果 | 日志 |
|---|---|---|
| OpenSpec 两个 change strict valid | 通过 | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| OpenSpec 任务进度 | **53/126**，remaining 73，task_id=63，8.1 done=true | [openspec-progress.log](logs/openspec-progress.log) |
| 8.1 证据检查 | **15/15** | [messages-contract-evidence-check.log](logs/messages-contract-evidence-check.log) |
| Markdown 相对链接 | **2378 条全部存在（91 个文件）** | [links-check.log](logs/links-check.log) |
| Git/工作树/证据哈希 | HEAD/分支与 8.1 文档范围 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |
| 环境 | 仅文档核对；未启动/重启/切换任何容器或 live | [environment.log](logs/environment.log) |

## 4. 限制与下一步

- 8.2-8.18 的内容类型全量校验/存储/历史、批量发送/业务通知/发送结果、发送状态与读取、撤回/删除/清除边界、搜索 worker/API/重建、流式追加/终态重试/多客户端、选项联动和全部矩阵/性能/故障均未实现；本契约和验收计划是后续实现的冻结输入。
- 现有代码仍只支持 `text/plain|image|file|sticker|custom`；`typing`/`stream` 等的接受、强制 Options 覆盖、119/120/121/122 类型及 2001 业务通知需在 8.2/8.3 按最终契约实现，不能用当前状态否定或绕过契约。
- 搜索/流式相关表（0008 `message_search_documents`/`message_search_tasks`/`message_stream_terminal_tasks`）是既有 schema 起点；8.8/8.11-8.15 必须补 worker/索引/终态写入和真实依赖验证，8.1 不宣称其已工作。
- 未创建 Notifications 服务、Files object 上传、客户端 UI 或独立验收；7.7/7.8/7.9 仍依赖这些能力。未提交/推送/归档/部署，也未进行清库/切 live。

## 5. 主要文件

- 新契约/验收计划：[openim-messages-contract.md](../../../../../../docs/engineering/openim-messages-contract.md)、[openim-messages-acceptance-plan.md](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)。
- 参考契约：[openim-message-options-disposition-contract.md](../../../../../../docs/engineering/openim-message-options-disposition-contract.md)、[openim-ws-v5-protocol-contract.md](../../../../../../docs/engineering/openim-ws-v5-protocol-contract.md)、[openim-message-pipeline-acceptance-plan.md](../../../../../../docs/engineering/openim-message-pipeline-acceptance-plan.md)。
- 计划/索引：[openim-im-parity-acceptance-plan.md](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[openim-im-parity-program.md](../../../../../../docs/refactor/openim-im-parity-program.md)、[evidence/README.md](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。
- 原始命令/校验日志/脚本：本目录 `logs/`。
