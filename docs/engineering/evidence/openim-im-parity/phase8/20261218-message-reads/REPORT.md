# openim-im-parity Phase 8：消息最新序号与按序号集合读取（任务 8.5）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 8.5。状态：**8.5 消息读取/最大序号已实现并通过真实依赖自测；8.2-8.4、8.6-8.18 未实现。** 本轮未提交/推送/归档/部署；未重启或切换 live；未使用 mock/内存替身/SQLite。

关联：[消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[会话契约](../../../../../../docs/engineering/openim-conversations-contract.md)、[会话验收计划](../../../../../../docs/engineering/openim-conversations-acceptance-plan.md)、[OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- 在 [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs) 增加 `room_message_max_seq` 与 `RoomMessageMaxSeqResponse`；它复用 7.5 `conversation_read_state` 的 active 成员校验和 `max(Redis 当前序号, rooms.last_seq)`，返回 `GET /v1/rooms/{room_id}/messages/max-seq` 的 `{room_id,max_seq}`；Redis/状态缺失按真实依赖错误返回 503，不伪造 0。
- 在 [service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs) 增加 `messages_by_seqs` 与 `MessageBySeqResponse`；校验 `seqs` 1..200 个唯一正整数，使用 active 成员与 `max(join_seq,min_seq)` 用户下界，只查 PostgreSQL 持久 `messages`，按 `room_seq` 升序返回，`omitted_seqs` 按数值排序列出缺失/不可见项；不读取 Redis 待持久化消息，不写消息/序号/事件。
- 在 [http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs) 注册 `POST /v1/messages/by-seq` 与 `GET /v1/rooms/{room_id}/messages/max-seq`；请求 `deny_unknown_fields`，错误复用既有稳定 API 错误 envelope。
- 消息级/群消息已读、会话已读、设置已读序号和最大序号/已读查询继续使用 7.5 的 `PUT /v1/conversations/{room_id}/read`（`target=all|sequence|messages`）与 `GET /v1/conversations/{room_id}/read-state`；本轮不增加第二套已读接口，也不放宽已读单调/成员边界。
- 未新增数据库迁移；使用既有 `messages`、`room_members`、`rooms` 与 Redis 序号；未改发送/持久化/推送/搜索/流式代码，未改 Web 代码。

## 2. 真实环境

- 真实 Rust 测试进程（隔离 Collaboration 服务装配）+ 真实 PostgreSQL 17 运行时库（迁移 0011）+ 隔离 Social Moments 栈的真实 Identity/Redis/NATS/Files；测试容器连接 `syncwave-social-it_default`，临时用隔离 PG runtime 角色 URL 覆盖 `SYNCWAVE_POSTGRES_URL`。
- 隔离 PG 启动并临时接入 Social 网络，测试完成后断开网络并停止；不重启/切换 live。真实测试通过 Identity 注册/登录用户、在隔离 PG/Redis 写入房间/成员/消息 fixture；不触碰 live。
- Web 回归在 Windows Node/pnpm 运行 `pnpm typecheck`、`pnpm lint`、`pnpm test`；未运行 Electron E2E（本轮无 Web/Electron 改动）。详见 [environment.log](logs/environment.log)。

## 3. 真实验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| `conversation_read_integration`（真实 PG/Redis/Identity；含新 max-seq/by-seq 用例） | **5 passed / 0 failed**：max-seq `max(Redis,persisted)`、第二设备、非成员、未认证、Redis 缺失 503；by-seq 按序返回持久消息/omitted、1..200/唯一/正整数校验、成员边界、群消息已读 target、跨设备 read-state、清除下界、other-member 隔离 | [cargo-conversation-reads.log](logs/cargo-conversation-reads.log) |
| `pin_integration` 回归 | **4 passed / 0 failed** | [cargo-pin-regression.log](logs/cargo-pin-regression.log) |
| `sync_v5_integration` 回归 | **5 passed / 0 failed** | [cargo-sync-v5-regression.log](logs/cargo-sync-v5-regression.log) |
| 静态检查 | `cargo check --workspace --locked`、`cargo fmt --all -- --check` 均 exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log) |
| Web 回归 | **118 passed / 0 failed**；typecheck/lint/test exit 0 | [web-typecheck.log](logs/web-typecheck.log)、[web-lint.log](logs/web-lint.log)、[web-test.log](logs/web-test.log) |
| 8.5 证据检查 | **12/12** | [message-reads-evidence-check.log](logs/message-reads-evidence-check.log) |
| Markdown 相对链接 | **2418 条全部存在（92 个文件）** | [links-check.log](logs/links-check.log) |
| OpenSpec | 两个 change strict valid；进度 **54/126**（remaining 72，task_id=67 done=true，8.5 已勾选，8.2-8.4/8.6-8.18 未勾选） | [openspec-progress.log](logs/openspec-progress.log)、[openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log) |
| Git/工作树/证据哈希 | HEAD/分支、工作树和 SHA-256 | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 实际覆盖要点

- max-seq：隔离群中真实持久消息到 seq3、Redis 当前序号为5；A 两设备 `GET max-seq` 均返回5；非成员 C 返回404 `conversation_not_found`，缺失认证401；删除真实 Redis sequence key 后返回503 `message_state_unavailable`，无伪造0。
- by-seq：请求 `[3,1,99,2,4]` 返回持久消息 seq1/2/3（按升序），`omitted_seqs=[4,99]`；Redis 缺失时仍能读取真实持久消息；非法空/重复/0/201项均为400 `invalid_request`；非成员403 `not_room_member`。
- 已读/群已读：A 对一个群消息调用 `PUT /v1/conversations/{group}/read`、`target=messages`，真实 last_read=3；A 第二设备 read-state 读到3/max=5；B 的 read-state 仍为0。消息级、群消息、会话级和设置序号已读沿用 7.5 已有的同一最终入口。
- 清除下界：A 对该群执行 7.6 `clear` 后 min_seq=5；A 的 by-seq `[1,2,3]` 全部进入 omitted（不泄露已清除消息）；B 的 by-seq 仍返回1/2；证明用户边界隔离与 `min_seq` 读穿。
- 未持久化序号：Redis current=5 但 PG 只有1..3；by-seq 不返回4/5，也不把它们伪装为历史/持久消息。

## 5. 限制与下一步

- 8.2-8.4 的全部内容类型、批量/业务通知、发送结果/服务端时间和 8.6-8.18 的删除/搜索/流式/选项联动/完整矩阵仍未实现；当前内容类型仍只支持 `text/plain|image|file|sticker|custom`，不能据本轮结果宣称全消息能力完成。
- 8.5 只新增 max-seq/by-seq 并复用 7.5 已读接口；未新增“已读回执接收者列表”等未冻结的新接口。按 8.1 契约，用户级消息删除（8.6/8.7）和物理删除/搜索读穿仍由后续任务实现；本轮 by-seq 只应用 active 成员、`max(join_seq,min_seq)` 等当前已冻结边界。
- 未运行 Electron E2E、搜索/流式/推送/通知/性能/故障矩阵；未进行独立验收。`room_message_integration` 等历史套件的既有 ACK/room_seq 失败仍在 7.5 报告中保留，未作为 8.5 验收。
- 未提交/推送/归档/部署；未清库/切 live；未使用 mock 或内存替身。

## 6. 主要文件

- [conversations.rs](../../../../../../syncwave-rust/services/collaboration/src/conversations.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)
- [conversation_read_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/conversation_read_integration.rs)
- [消息契约](../../../../../../docs/engineering/openim-messages-contract.md)、[消息验收计划](../../../../../../docs/engineering/openim-messages-acceptance-plan.md)、[OpenSpec tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)
- 本轮脚本/原始日志见本目录 `scripts/`、`logs/`。
