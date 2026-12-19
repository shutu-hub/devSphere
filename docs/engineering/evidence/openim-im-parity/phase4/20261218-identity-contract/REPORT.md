# openim-im-parity Phase 4：Identity 契约与验收计划冻结（任务 4.1）

日期：2026-12-18（Asia/Shanghai；命令日志时间为 UTC）；分支：`refactor`；HEAD：`ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`；对应任务：[tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 4.1。状态：**任务 4.1 的契约/验收计划冻结与文档校验完成**；不是实现、功能验收或最终独立验收声明。

关联：[proposal](../../../../../../openspec/changes/openim-im-parity/proposal.md)、[design](../../../../../../openspec/changes/openim-im-parity/design.md)、[openim-identity spec](../../../../../../openspec/changes/openim-im-parity/specs/openim-identity/spec.md)、[Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)、[Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md)、[总验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md)、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md)、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md)、[桌面 UI 合同](../../../../../../docs/engineering/desktop-ui-design-contract.md)。

## 1. 本轮变更

- 新增 [Identity 契约](../../../../../../docs/engineering/openim-identity-contract.md)：冻结用户公开字段、多端会话/登出/强制下线、资料与管理员查询、全局接收选项、用户命令、客户端配置、在线状态、通知账号/管理等级、内部 service caller 范围、权限矩阵、待实现 DDL、配置、UI 和 OpenIM 功能映射。
- 新增 [Identity 验收计划](../../../../../../docs/engineering/openim-identity-acceptance-plan.md)：覆盖 6 条 Requirement、17 个 Scenario、契约中的 35 个方法与路径、46 个用例 ID；冻结真实依赖/fixture、负向权限、并发/幂等、故障、性能、迁移/无外键、UI 与最终证据门槛。
- 在 [OpenSpec design](../../../../../../openspec/changes/openim-im-parity/design.md) 增加“阶段契约与验收计划索引”，明确链接上述契约与验收计划；在 [tasks](../../../../../../openspec/changes/openim-im-parity/tasks.md) 勾选 4.1，OpenSpec 进度为 **19/126**。
- 在 [桌面 UI 合同](../../../../../../docs/engineering/desktop-ui-design-contract.md) 登记 Identity 扩展说明：设置对话框内新增资料/全局通知/登录设备，以及联系人/群成员资料卡在线状态；不新增导航、不新增官方 shadcn 控件/框架，在线状态为连接级瞬态。
- 更新 [总验收计划](../../../../../../docs/engineering/openim-im-parity-acceptance-plan.md) §3.1 链接与状态、[程序计划](../../../../../../docs/refactor/openim-im-parity-program.md) §3.4、[证据索引](../../../../../../docs/engineering/evidence/openim-im-parity/README.md) Phase 4 行。
- 仅完成文档/契约/验收计划冻结：未修改 Identity 业务代码、迁移、PowerShell/Rust/React 运行配置、数据库、NATS、Redis、Gateway、容器或 live 服务；未执行提交、推送、归档、部署或生产数据操作。
- 旧任务 3.9 证据目录及其 `artifact-sha256.txt` 未改写。因本轮更新了共享文档（任务/设计/验收计划/README 等），相关旧 manifest 中共享文档哈希仍代表 3.9 时的快照；本轮文件由本目录 [artifact-sha256.txt](logs/artifact-sha256.txt) 绑定。3.9 的“64 KiB 控制字符内容 + JSON 转义超过 256 KiB NATS 流上限”极端边界继续保持其 **blocked** 结论，本轮不宣称修复。

## 2. 冻结内容摘要

- **用户/资料**：UserInfo 保留现有 `id` 并新增 `ex`、`global_recv_msg_opt`、`app_manager_level`；`id`/`username`/等级/凭据不可由客户端修改；公开查询、批量查询、账户检查和管理员分页检索的权限与错误码明确。
- **权限**：权限矩阵覆盖本人、他人、服务调用者、平台管理员、等级 0-4；平台管理员来自 `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` allowlist，不由 `app_manager_level` 推导；等级 3/4 通知账号无交互凭据，业务通知发送资格为等级 ≥2。
- **会话**：本人可查询活跃会话并终止自己的任一/当前会话；平台管理员可按平台或全部强制下线；重复登出/强制下线幂等，撤销使访问/刷新令牌、一次性 WS 票据和后续建连失效，既有 Gateway 连接按会话检查窗口关闭。
- **设置/扩展数据**：全局接收设置值域 0/1/2；用户命令和客户端配置按用户隔离、幂等/冲突/分页语义与 DDL 主键/长度约束冻结；管理员可通过受权接口维护他人数据，普通用户不能写他人或把自己提升。
- **在线状态**：真实 Realtime 租约来源；外部 `POST /v1/users/online-status` 与 WS v5 presence 帧共享平台集合语义；最多 1000 个目标/订阅、每用户最多 64 个平台；任一目标失败整次失败，依赖失败不伪造离线；不返回 device/session/token/connection/background 信息。可见性为任意有效已认证用户查询已存在用户，不提供全站在线目录。
- **通知账号**：真实 users 行、服务端生成 ID/合成唯一用户名、无凭据；平台管理员受权创建/查询/更新/等级控制；风险等级 3/4 需无交互凭据/会话；业务通知发送资格以当前真实身份为准。
- **DDL**：`users` 三列及约束/两个索引，`user_commands`、`user_client_configs` 两个无外键表与 runtime DML grant；迁移名称建议 `0003_openim_identity_settings.sql`，仅冻结不应用。
- **OpenIM 对齐与差异**：保留 Syncwave 既有公共注册与 `id` 字段；不提供共享 admin token、admin 批量建号、全站目录/在线 token detail、统计/导出等非本规格范围能力；客户端配置写入由 OpenIM 的 admin-only 扩展为本人或平台管理员（按 `openim-identity` 规格“用户 A 写入自己的客户端配置”）。映射见契约 §1.1。
- **UI**：设置对话框增加资料、消息通知、登录设备分区；联系人/群成员在线状态界面遵循加载/未知/错误/收敛和无假值要求；管理 API、内部接口和他人资料写入不进入渲染层 allowlist；沿用现有主题/shadcn 组件/ TanStack Query，在线状态只作连接级瞬态。

## 3. 验证与命令

本轮无新增/修改可编译业务代码，因此未运行 cargo/pnpm 构建或单元测试；任务 4.1 的验证范围为文档链接、OpenSpec 与契约/计划覆盖校验，不将文档校验冒充功能测试。

| 验证 | 命令/脚本 | 结果 |
|---|---|---|
| OpenSpec strict（当前 change） | `node <openspec-cli> validate openim-im-parity --strict` | 退出码 0，`Change 'openim-im-parity' is valid` |
| OpenSpec strict（受影响旧 change） | `node <openspec-cli> validate im-openim-message-pipeline --strict` | 退出码 0，`Change 'im-openim-message-pipeline' is valid` |
| OpenSpec 进度 | OpenSpec CLI `instructions apply --change openim-im-parity --json`（Node 采集） | 退出码 0；progress=19/126、remaining=107、state=ready、任务 4.1 done=true |
| 契约/计划覆盖校验 | [check-identity-contract.js](logs/check-identity-contract.js) | 退出码 0；documents=9；requirements=6 missing=0；scenarios=17 missing=0；contract_endpoints=35 plan_endpoints=35 missing=0；case_ids_defined=46 referenced=46 undefined=0；权限角色与 DDL 锚点均通过；failures=0 |
| 相对链接检查 | [check-links.js](logs/check-links.js) | 见本文件 §3 链接检查记录（最终输出保存在 [links-check.log](logs/links-check.log)） |
| 工作树/版本绑定 | `git rev-parse HEAD`、限定路径的 `git status --short` | HEAD 与上方一致；相关文件为未提交/未跟踪状态，未清理/提交 |

命令原始输出：

- [openspec-validate-openim-im-parity.log](logs/openspec-validate-openim-im-parity.log)
- [openspec-validate-im-openim-message-pipeline.log](logs/openspec-validate-im-openim-message-pipeline.log)
- [contract-check.log](logs/contract-check.log)
- [openspec-progress.log](logs/openspec-progress.log)：progress=19/126，任务 4.1 done=true。
- [git-revision.log](logs/git-revision.log)、[worktree-status.log](logs/worktree-status.log)
- [openspec-instructions-apply.json](logs/openspec-instructions-apply.json)：原始 JSON 输出。
- [links-check.log](logs/links-check.log)：本轮最终链接检查计数以该日志为准。

### 3.1 链接检查记录

`check-links.js` 检查本变更、旧被扩展 change、Phase 0-4 证据、相关 `docs/engineering/openim-*.md`、桌面 UI 合同和程序/证据索引中的相对 Markdown 链接。当前最终结果：`checked_relative_links=623`、`all_relative_links_exist=true`、`checked_markdown_files=48`。若任一链接缺失，脚本退出非 0；最终链接日志见 [links-check.log](logs/links-check.log)。

### 3.2 文件清单与哈希

当前文件 SHA-256/字节数清单见 [artifact-sha256.txt](logs/artifact-sha256.txt)。该清单覆盖本轮新增/修改文档、本报告、校验脚本和原始日志（不含清单自身，也不改写此前任务证据目录）。

## 4. 覆盖与副作用边界

- 6 条 Identity Requirement、17 个 Scenario 全部出现在验收计划覆盖表中；35 个契约方法/路径全部被计划端点覆盖表覆盖；46 个 `IDN-*` 用例 ID 在计划中定义且无未定义引用。
- 权限矩阵明确检查了本人、他人、服务调用者、平台管理员、管理等级；含强制下线、客户端配置、通知账号、在线状态操作行；内部 caller 范围在契约 §3.7 与计划 §3.3 交叉列出。
- 本任务未生成任何用户/消息/文件/会话测试数据，未连接或修改业务数据库/Redis/NATS/Gateway，未执行真实功能验收；所有功能/负向/性能/UI 用例仍是未执行状态（由 4.2-4.10 与 11.x 承接）。
- 任务 4.1 标记完成只表示上述契约与验收计划已冻结并通过文档检查；不表示 4.2-4.10、真实 UI、业务通知发送或最终独立验收完成。真实业务通知发送的“不能冒用身份”完整场景还依赖任务 8.3；最终独立验收仍由未参与实现的 Agent 执行（12.11）。

## 5. 结论

任务 4.1 文档冻结自测通过（OpenSpec strict、Identity 契约/计划覆盖校验、约束链接检查）。这仍是实现者自测；不是功能通过、独立验收或生产容量声明。下一步按任务顺序进入 4.2 Identity 迁移，未获相应实现授权前不应用 DDL、不修改业务代码。
