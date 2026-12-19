# openim-im-parity Phase 6：群/成员/申请接入唯一最终 `/v1/sync` v5（任务 6.9）

日期：2026-12-18（Asia/Shanghai）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 6.9。状态：**6.9 实现与自测完成**。`/v1/sync` 当前 token 为唯一最终 v5，群/成员/申请权威集合、`/v1/rooms/group-ids`、`/v1/rooms/group-changes` 与 Web 同步 token 校验已更新；真实隔离 PostgreSQL/Identity/Redis/NATS 测试、协作包质量门禁通过。不是最终独立验收，2.4/2.5 其余最终集合、Web/Electron 全量 v5 迁移、6.10-6.11 与 UI 仍未完成。

关联：[群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链验收计划](../../../../../../docs/engineering/openim-relationships-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)。

## 1. 实现

- `services/collaboration/src/sync.rs`：
  - token 版本直接为 **v5**（`TOKEN_VERSION=5`、`TOKEN_PREFIX="v5"`）；删除对其他版本号前缀的特殊解析和旧 token reset 测试，非当前 token 按无效输入 fail-closed，不读取/迁移旧格式。
  - `/v1/sync` 响应新增：
    - `groups`: active 已加入群完整群摘要（`RoomSummary` + 群字段，含 `owner_user_id/member_count/announcement/introduction/ex/group_type/need_verification/look_member_info/apply_member_friend`），direct/退出/解散群不出现；
    - `group_members`: 调用者 active 群中的全部 active 成员，按 `(room_id,user_id)` 升序，含 `room_acl_version` 与成员完整字段（`role/membership_epoch/join_seq/muted_until/joined_at/join_source/inviter_user_id/operator_user_id/group_nickname/member_ex/member_acl_version`）；
    - `group_join_requests`: 调用者可见的 pending incoming/outgoing 申请（含 `direction`），按申请 `id` 升序。
  - 三个新片段各自分页并记录 done/cursor；一轮完成前不标记完成，整轮全部片段完成后下一次调用开启新一轮完整枚举；失败/非法 token 不签发新 token、不把旧缓存冒充完成。
- `services/collaboration/src/service.rs`、`http.rs`：
  - 新增 `GET /v1/rooms/group-ids`（真实 active group IDs + REPEATABLE READ 快照 cursor）和 `GET /v1/rooms/group-changes?cursor=&limit=`（真实 `user_control_events` 的 group added/removed、过滤 direct、cursor/limit、历史无法覆盖返回 `409 reset_required`，`reset_scope=group_changes`）。
- 测试：`sync_v3_integration.rs` 更新为 `sync_v5_integration.rs`，新增群/成员/申请同步、`group-ids`/`group-changes`、分页失败重试、移除/重入与重建服务恢复杂例；`Cargo.toml` 测试目标同步改名。
- Web：`chat-validation.ts` 的同步 token 校验更新为 v5，`isV4Token` 更新为 `isV5Token`，`chat-validation.test.mjs` 同步更新。
- 文档：更新群组契约/验收计划、关系链契约/验收计划/前端数据契约、G2 UI 合同、消息管线验收计划、整体验收计划、程序计划、OpenSpec design/tasks、证据索引及协作 README。
- 无新数据库迁移；无 live 服务重启或切换。

## 2. 环境

- live Syncwave 容器仍为 `Exited(255)`，未重启/切换 live。
- 使用隔离网络 `syncwave-jw-isolated` 的真实 PostgreSQL/Redis/NATS/Identity；`sync_v5_integration`、`group_management`、`pin` 与 lib 测试通过真实隔离依赖验证，无 mock/内存替身。
- 本轮工作区同时存在并行 Social/Files 改动；协作测试配置因此从本地 env 注入了一个测试专用 `SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN` 值（不写入生产配置），不改变被测业务逻辑。
- 完整环境、容器状态、live 仍停止、Identity/Collaboration 健康、PostgreSQL probe 与 Web host 工具链见 [isolated-test-environment.log](logs/isolated-test-environment.log)。

## 3. 验证结果

| 验证 | 结果 | 日志 |
|---|---|---|
| Collaboration unit | **54/54 passed** | [cargo-test-collaboration-lib.log](logs/cargo-test-collaboration-lib.log) |
| `/v1/sync` v5 群/成员/申请与 group ID/change 集成测试 | **5/5 passed**（双设备、权限、移除/重入、分页失败、重建恢复、全量/增量/过滤/history reset） | [cargo-test-sync-v5-isolated.log](logs/cargo-test-sync-v5-isolated.log) |
| 完整 `group_management_integration` 回归 | **19/19 passed** | [cargo-test-group-management-isolated.log](logs/cargo-test-group-management-isolated.log) |
| `pin_integration` 回归 | **3/3 passed** | [cargo-test-pin-isolated.log](logs/cargo-test-pin-isolated.log) |
| 协作包 scoped 格式/检查/clippy | `cargo fmt -p`、`fmt --check`、`cargo check -p`、目标 `clippy -D warnings`（允许既有 lint 分类）exit 0 | [cargo-fmt-collaboration.log](logs/cargo-fmt-collaboration.log)、[cargo-fmt-check.log](logs/cargo-fmt-check.log)、[cargo-check-collaboration.log](logs/cargo-check-collaboration.log)、[cargo-clippy-sync-v5.log](logs/cargo-clippy-sync-v5.log) |
| Workspace check | `cargo check --workspace --locked` exit 0 | [cargo-check-workspace.log](logs/cargo-check-workspace.log) |
| Web | `typecheck` exit 0；定向 `chat-validation.test.mjs` **8/8 passed** | [web-typecheck.log](logs/web-typecheck.log)、[web-chat-validation-tests.log](logs/web-chat-validation-tests.log) |
| 证据一致性检查 | **19/19**（含源码/测试目标/环境/日志交叉检查） | [groups-sync-evidence-check.log](logs/groups-sync-evidence-check.log) |
| OpenSpec | 两个 change strict valid；进度 **42/126**（remaining 84，task_id=51 done=true，6.9 已勾选） | [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)、[openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)、[openspec-progress.log](logs/openspec-progress.log) |
| Markdown 相对链接 | 1871 条全部存在（76 个文件） | [links-check.log](logs/links-check.log) |
| Git/工作树/证据清单 | 分支/HEAD、目标文件工作树状态与 SHA-256 清单（未提交/推送/归档/部署） | [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)、[artifact-sha256.txt](logs/artifact-sha256.txt) |

## 4. 限制与边界

- `stickers_integration` 运行时因隔离栈缺少 Files 服务而失败（`syncwave-s1-files-app` DNS 不可用），其 token 前缀断言已编译；不作为 6.9 通过证据（[cargo-test-stickers-isolated.log](logs/cargo-test-stickers-isolated.log)）。
- 全量 Web 测试当前 103 passed/3 failed，失败均在并行 Social moments 测试（`moments-policy`/`moments-validation`），不属于本轮同步改动；本轮只使用 typecheck 与定向 chat-validation 结果（全量记录见 [web-tests.log](logs/web-tests.log)，不作为 6.9 通过证据）。
- 全局 `cargo fmt --all -- --check` 当前因并行 Social/Files 源文件未格式化而不干净；协作包 scoped fmt/check 通过，workspace check 通过。6.9 证据不把全局格式检查计为通过。
- 集成测试使用真实隔离 PostgreSQL/Identity 加进程内 Collaboration router；真实双 Gateway BFF、浏览器/Electron 的断线重连与完整 WebSocket v5 链路仍由任务 2.6/2.7/2.8/11.2/11.15 验收，本轮不声称完成。
- `2.4/2.5` 的本人资料/设置、会话、通知接收设置等其余最终集合仍未实现；5.7 关系片段已有 v5 载体但自身双设备/失败/撤销验收未执行；6.10 真实群 E2E、6.11 负向测试、UI 仍未完成。
- 旧版本兼容清理债务（WebSocket v4 客户端/旧同步 token/消息指纹 v1/内部事件 v1-v2）仍按对应最终化任务处理；本轮仅完成 `/v1/sync` token v5 与群/关系片段载体，不宣称全部旧版本代码已清除。
- 未提交、未推送、未归档、未部署；live 未重启。隔离 Collaboration 容器仍运行，仅供隔离测试。

## 5. 主要文件

- [sync.rs](../../../../../../syncwave-rust/services/collaboration/src/sync.rs)、[service.rs](../../../../../../syncwave-rust/services/collaboration/src/service.rs)、[http.rs](../../../../../../syncwave-rust/services/collaboration/src/http.rs)、[Cargo.toml](../../../../../../syncwave-rust/services/collaboration/Cargo.toml)。
- [sync_v5_integration.rs](../../../../../../syncwave-rust/services/collaboration/tests/sync_v5_integration.rs)、[chat-validation.ts](../../../../../../syncwave-web/src/shared/api/chat-validation.ts)、[chat-validation.test.mjs](../../../../../../syncwave-web/tests/chat-validation.test.mjs)。
- [群组契约](../../../../../../docs/engineering/openim-groups-contract.md)、[群组验收计划](../../../../../../docs/engineering/openim-groups-acceptance-plan.md)、[关系链契约](../../../../../../docs/engineering/openim-relationships-contract.md)、[关系链前端数据契约](../../../../../../docs/engineering/openim-relationships-frontend-data-contract.md)、[G2 UI 合同](../../../../../../docs/engineering/contacts-groups-ui-design-contract.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)。
- 环境、运行脚本、检查器、OpenSpec/链接/git 日志与 SHA-256 清单见本目录 `logs/`。
