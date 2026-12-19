# 同频（Syncwave）Agent 指南

本项目正在从现有 Java + Vue 系统重构为生产级 IM 平台。以下事实和约束对所有 Agent、开发者和验收者生效。

## 1. 当前项目事实

- 项目名称：**同频（Syncwave）**，技术名称/代码前缀 `syncwave`。当前工作区路径仍为 `C:\Project\开发项目\devSphere`，这是历史路径；现有 Java/Vue 目录、遗留模块名和数据库名暂不改，直到明确迁移变更。
- 工作区：`C:\Project\开发项目\devSphere`；当前分支：`refactor`。
- 当前仓库仍保留遗留 Java/Spring Boot + Vue 3 工程；目标技术骨架已在 `syncwave-rust/` 与 `syncwave-web/` 创建并完成 S1 技术验证，S2 Identity 认证、S3 Collaboration 真实房间/成员/消息/已读（含 Outbox 源事件）、S4 Realtime/Outbox（Outbox Worker、JetStream、单 Router、双 Gateway、租约/会话撤销/协议/故障注入）、S5 同步恢复（`/v1/sync`、history/after_change、早期撤回、`message.updated` 路由、reset/校准）与 S6 React 聊天页（真实注册/登录、房间/成员/消息/已读/撤回、`/v1/sync`、Main 持有的实时 WebSocket、待发、长历史虚拟列表、官方 Message 组件与 `theme-blue` 主题）已实现并完成真实 Electron E2E 自测；S7 最终独立验收尚未执行。**2026-12-17 当前进度**：G2 联系人/好友/备注/黑名单/群管理、置顶、Files/图片/文件消息/群头像、Stickers 收藏与 sync v4、WS v3、Electron Files/Stickers/群聊参考布局（`im-group-chat-layout`，用户参考图）均已实现并自测/live 测试；最终性能/两轮故障/独立验收已执行，最终独立验收结论 **passed（仅限 Lead 定义范围；未验证/waived 项见 [最终验收报告](docs/engineering/evidence/wechat-im-parity/final/20261217-final/REPORT.md)）**；**尚无消息编辑、Social、生产部署或生产验收**，不能把当前阶段当成完整 IM。状态以 [最终验收计划](docs/engineering/wechat-im-parity-acceptance-plan.md) 和各证据报告为准。
- 现有 Java 模块：`shutu-auth`、`shutu-chat` 所在 `devSphere-chat`、`shutu-module`（OSS/邮件短信）、`shutu-admin`、`shutu-gateway`、`shutu-commons`、`devSphere-interview`；现有前端在 `dev-sphere-frontend-main`（Vue 3 + Vite + Pinia）。
- **Social Moments（2026-12-18 Apply 中）**：`services/social` 后端（`social-server`/`social-migrate`/`social-outbox`、`syncwave_social`、独立角色）、Identity/Collaboration/Files 的窄接口扩展、Electron/React 朋友圈客户端已实现并完成真实依赖/打包 Electron 自测（含 5.11 UI 无障碍/响应式、隐私开关、5.12 多图/视频/重试/取消/会话过期 E2E、4.11 PostgreSQL 重启恢复、4.12/6.4 临时集群应用前备份/迁移演练、6.1 代表性 seed/EXPLAIN/SQL P99、6.2 A/B/媒体/10 分钟 soak、4.10 批量/计数事务规则测试、6.3 验收矩阵、v5 WebSocket 协议/关系写入 UI 与 Moments 关系缓存 E2E）；用户已确认 1.4 时间要求豁免、4.12/6.4 接受临时集群演练、授权 Web 协议对齐 v5，并接受在当前非冻结工作树执行最终验收。第 4 轮独立验收结论 **passed**（[报告](docs/engineering/evidence/social-moments/final/20261218-independent-4/REPORT.md)），范围限于用户决定与报告披露的容量/长期限制；前 3 轮仍为 failed 历史。任务 1.1–6.6 均已勾选；未提交、未推送、未归档、未生产部署，`passed` 不授权这些操作。
- 目标系统范围是**完整生产级 IM 与协作平台**，不仅是复制现有功能；AI 面试暂不纳入本轮。完整能力、owner 与阶段见 [完整 IM 系统目标](docs/refactor/complete-im-system-scope.md)。
- 目标技术栈：Electron桌面壳 + React/TypeScript/Vite单SPA renderer（Router/Query/Zustand/Tailwind/shadcn）；Rust + Tokio/Axum/Tower/SQLx；PostgreSQL/Redis/NATS/MinIO。首先验收Windows预览，不宣称多平台/正式签名发布。
- 目标架构：六类服务职责（Identity、Collaboration、Social、Files、Notifications、Realtime），各业务服务独立数据库/迁移，Outbox/Inbox/Worker 仅在真实职责成立时建立；Realtime 包含 Gateway 与 Router Worker、无业务库；Redis 只做缓存、在线租约和路由；JetStream 做持久业务事件，Core NATS 做可丢失节点瞬时投递。
- OpenSpec 已初始化：`openspec/`、`.agents/skills/openspec-*`；当前工作区可能包含尚未提交的规划文档和 OpenSpec 文件。不要在未获授权时提交、推送、归档、删改他人变更或切换分支。

### 1.1 已确定的技术架构与组件边界（不得随意替换）

| 层次 | 已确定技术/组件 | 职责边界 |
|---|---|---|
| 桌面壳 | Electron（当前Windows预览） | Main/Preload处理必要窗口与受控系统边界，不复制Rust业务规则 |
| 渲染层 | React + TypeScript + Vite + React Router | 单SPA、feature-first，不引入微前端或第二前端运行时 |
| **UI组件** | **shadcn/ui + Tailwind CSS** | 基础控件使用官方registry/CLI生成的shadcn源码并自维护，主题/token统一 |
| UI底层/图标 | shadcn所需Radix依赖、lucide-react | Radix是基础依赖、Lucide是图标，不是另一套UI组件库；不混入其他UI体系 |
| 正式业务缓存 | TanStack Query | HTTP历史和WS正式实体共用权威缓存 |
| 本地交互状态 | Zustand | 草稿、待发、弹窗、连接展示等，不建第二正式实体store |
| 后端 | Rust + Tokio + Axum + Tower/tower-http | 各服务职责清楚，HTTP/WS适配复用业务操作，不建通用执行引擎 |
| 数据访问 | SQLx + PostgreSQL | 显式SQL、本地事务、独立角色/迁移，禁止跨服务访问业务库 |
| 消息/派生状态 | async-nats + JetStream/Core NATS；Redis | 持久事件与瞬时投递分开，Redis不是事实源 |
| 文件与验证 | MinIO/S3（能力进入后）；Rust测试、Node测试、Playwright/Electron | 只引入当前真实需要的能力，mock不替代真实依赖/桌面验收 |

- **新React/Electron工程只使用shadcn/ui主组件体系。** Button、Dialog、Input、Badge、Select、Tooltip等有适用组件时必须实际使用shadcn源码，不能只称“类似shadcn”或手写一套基础控件替代。Radix底层依赖按该组件所需引入，不能擅自切换到另一UI实现。
- **颜色和基础控件外观以shadcn主题原生语义token为准。** 使用 `background/foreground/card/primary/secondary/muted/accent/destructive/border/input/ring` 等主题变量和组件原生变体，不在页面或组件源码中另造hex色板、渐变皮肤或大段自维护视觉CSS；布局间距可以用Tailwind结构工具类，无障碍所需的44px尺寸、禁用对比度与reduced-motion规则可最小化维护。`Message`、`Bubble`、`Avatar` 使用官方 [message](https://ui.shadcn.com/docs/components/base/message) 组件源码，当前无真实消息时不得为了展示而填假消息。
- **界面文案保持微信/WhatsApp式克制。** 主界面只保留导航、搜索、真实空态、真实技术状态和必要操作；不要把技术预览免责声明、阶段徽标、范围解释、提示语或页脚口号堆进界面。未接入的业务用真实空态表达，不在设置/空态以外重复解释。
- 不自行引入Ant Design、MUI、Mantine、Bootstrap、Element Plus或其他第二套UI/主题/表单体系；遗留Vue已有依赖仅保留迁移基线，不适用于新renderer，也不得为清理它们改用户旧工程。
- 微信式三栏、业务页面、空态和布局CSS可以原创；基础控件、颜色/token、焦点/禁用/错误等遵循同一组件合同。不得用“代码精炼”“示例方便”绕过既定UI选型。
- 新增运行时依赖需有当前真实用途；**新增/替换UI框架或组件库须先说明必要性、影响和兼容成本，更新OpenSpec/设计合同并取得用户明确授权**，不能因教程、生成器默认或个人偏好引入。
- 具体版本以package.json、pnpm-lock.yaml、Cargo.toml/Cargo.lock及工具链锁定为准；[桌面UI合同](docs/engineering/desktop-ui-design-contract.md)和[开发规范](docs/engineering/development-standards.md)负责落地验证，不在索引中维护第二份版本清单。

## 2. 先读什么

实现、评审或验收任何变更前，按范围读取：

1. [完整 IM 系统目标](docs/refactor/complete-im-system-scope.md)
2. [生产级目标架构](docs/refactor/production_architecture.md)
3. [技术架构与实施基线](docs/refactor/technical_architecture.md)
4. [开源 IM 架构调研](docs/refactor/im_architecture_research.md) 与 [逐项目深度分析](docs/refactor/im_projects_deep_dive.md)（如存在）
5. [P1 核心消息链路与项目骨架设计](docs/refactor/core-message-skeleton-design.md)
6. [分布式 IM 深度调研（Go/Java/Rust 与连接/存储/协议）](docs/refactor/im_distributed_research.md)
7. [IM 源码级复核报告（本地克隆与证据）](docs/refactor/im_source_research.md)
8. [低分项设计加固（同步、扩展、安全与可观测性）](docs/refactor/design-hardening.md)
9. [设计复核：合理性与过度设计审查](docs/refactor/design-review.md)
10. [项目开发规范](docs/engineering/development-standards.md)
11. [生产级验收标准](docs/engineering/acceptance-standard.md)
12. [第一性原理与精炼设计提示词](docs/engineering/lean-design-prompt.md)
13. [P1 分阶段执行计划](docs/refactor/p1-execution-plan.md) 与 [工程骨架专项验收计划](docs/engineering/p1-skeleton-acceptance-plan.md)
14. [桌面UI Design Freeze](docs/engineering/desktop-ui-design-contract.md)
15. [P1 核心验收计划](docs/engineering/p1-core-acceptance-plan.md)（S2–S7 目标、并发/故障与最终独立验收预算）与 [P1 执行计划](docs/refactor/p1-execution-plan.md)。
16. 当前变更的 `openspec/changes/<change>/`（proposal/design/specs/tasks）、验收计划和实际代码/配置。

参考开发规范源：`C:\Users\殊途\Documents\Codex\2026-12-02\ton\outputs\shenlan-dev-skills`。只读其中与当前任务相关的专题；项目规范文档是落地约束。

## 3. OpenSpec 工作流（硬规则）

- 实质性功能、接口、事件、数据模型、权限、同步、部署或架构变化，必须先有 OpenSpec change：`proposal.md`、`design.md`、`specs/.../spec.md`、`tasks.md`；需要时先补验收计划。
- 规划阶段不直接改业务代码；实现必须等待新的明确请求/授权后再进入 Apply。
- 工作步骤：读取 `openspec/context --json` 和 `openspec/config.yaml` → `openspec new change <kebab-name>`（或继续当前 change）→ 生成/更新工件 → `openspec validate <change>` → 冻结设计 → 实现 → 自测 → 独立验收 → 授权后归档。
- 规格用中文写，保留 `SHALL`/`MUST` 和约定头部结构；设计、任务、验收、代码和权威文档必须一致。不得通过修改冻结规格/削弱断言让失败变通过。
- 设计冻结前明确：owner/服务边界、核心操作与状态、数据库/约束/迁移、API/事件/WS/同步契约、权限、事务/并发、失败/重试/恢复、观测、验收预算和未决项。
- OpenSpec 配置见 `openspec/config.yaml`；不要覆盖已有的项目 context/rules。

## 4. 架构与实现边界

### 服务/数据

- 每个业务事实只有一个可写 owner；禁止跨服务数据库访问、跨库 JOIN、共享可写实体/表或中央 Worker 写所有业务库。
- Collaboration 拥有好友、房间、成员、消息、会话、聊天已读/未读、变更日志和 Outbox；Identity 拥有身份/功能权限；Social 拥有动态；Files 拥有文件元数据/对象引用；Notifications 拥有通知记录/发送；Realtime 不拥有权威业务表。
- 在线路由属于 Realtime Router Worker；Collaboration 不感知节点和 socket。路由/Realtime 使用成员/权限投影时必须带版本，权限撤销 fail-closed，不能仅凭握手时认证或陈旧 Redis 路由投递内容。
- 强事务留在本地服务，跨服务通过公开 API、版本化事件、Outbox/Inbox 和补偿协作；不声称跨系统 exactly-once。
- 目标不要求第一天把所有服务都变成重型集群，但长期边界、数据所有权和事件契约必须清楚。

### 消息与同步

- 消息写入：同房间统一锁顺序并复验权限、幂等、分配 `room_seq`、写消息/变更日志/Outbox 同一 PostgreSQL 事务；提交成功后才返回 `persisted` ACK。事务内无外部网络调用。
- 正常发送一次；结果未知的再次发送复用 client_msg_id，按不可变原请求指纹判断同键内容，编辑/撤回不改原确认身份。可信原发送者查询已有最小 ACK 不等于新发送；新键必须复验当前房间权限，不绕过身份撤销。
- 实时推送是加速路径，统一 `/sync`（不透明组合游标）和数据库同步是恢复路径；游标过期返回 `reset_required`，不能静默丢变化。
- Outbox/Inbox、JetStream durable consumer、失败记录/死信和重放在真实发布/持久消费责任成立时必须实现验证；纯 Router 不为套模板建业务 Inbox。队列有界，毒消息先持久失败记录再 ACK，不承诺跨系统原子事务。
- NATS JetStream 与 Core NATS 逻辑隔离；事件只带必要 ID/版本/摘要及受控小消息正文，文件内容放 MinIO；Redis 故障不能导致已提交消息永久不可恢复。
- 正常查询/写入/已读/WS 直接执行，不默认自动重试、同步、补偿或通用包装；输入/权限/冲突不重试，未知结果不盲目重发。具体准则见精炼设计提示词，不能以精炼为由省略权限/事务/生命周期。
- 总 token 的控制/目录进度与房间内容恢复进度独立；正常 WS 合并展示，不每条补拉。首次/重连/缺口/过期及不可检测瞬时漏投的独立有界校准才恢复；稳定分页/成员 epoch 版本合并，旧移除不清新重入。窗口/预算在相关实现前冻结。

## 5. 开发与验证规则

- **单一最终版本（2026-12-18 用户指令）**：本项目只有一个版本，即当前最终版本。协议、WS 子协议、`/v1/sync`、内部事件、消息指纹、数据库 schema 和接口字段直接按最终形态设计/实现；不保留、不新增旧版本/双版本解码、旧客户端协议拒绝/迁移特例、旧同步 token 重置、旧消息行兼容、旧数据回填、旧证据兼容任务。历史文档、旧 change 和证据只作档案，不作为当前实现或验收要求；旧版本代码在其对应最终化任务中直接替换或删除，测试只验证当前最终契约。需要清空本地库、合并迁移或切换 live 时先向用户确认。

- 先确认需求和设计冻结，再实现；沿用项目/服务现有结构，不因示例引入新框架或第二套组件库。
- 后端代码按业务能力组织，入口/Service/Repository/Domain/Adapter 职责清楚；领域/应用层不依赖 HTTP 类型；共享 crate 不放业务表实体。
- 没有真实职责不建空层/文件；抽象只为实际重复或替换收益，不为每个 Service 建 Interface/Impl，不预建通用 RetryExecutor、同步/幂等/补偿引擎或第二套正式缓存。冻结与验收按已批准当前 change 范围，不把后续规模机制作为裸骨架前置。
- 数据库变更使用独立迁移、真实 PostgreSQL 语义、明确索引/查询/锁/连接池/资源清理；不能用 SQLite/mock 证明 PostgreSQL 事务语义。
- 核心接口和链路先建立规则断言与可执行失败基线，再做完整实现，并用不同合法数据/参数/事件序列复验；禁止样例特判、测试绕路、吞错误求绿。
- 前端先有设计合同/Design Freeze/受影响 Surface；所有可读文字与有效背景对比度至少 4.5:1；焦点、键盘、触控、响应式、reduced motion、真实加载/错误状态必须验证。
- 前端正式实体只有一份权威缓存（TanStack Query）；HTTP 历史与 WS 正式消息合并到同一缓存；Zustand 只放本地交互/待发/通话状态。连接对象、媒体流、定时器有独立生命周期和清理。
- Electron Main/Preload仅处理必要桌面边界，窄IPC验证可信frame/参数；nodeIntegration关闭、contextIsolation/sandbox/webSecurity启用，CSP/导航/新窗/权限受控。不关闭安全选项绕过CORS，不在Main复制Rust业务；真实打包加载、窗口和生命周期需验证。
- 验证层次按风险组合：规则/单元、真实集成、契约、真实入口/端到端；全 mock 不能证明数据库事务、权限、外部调用或用户结果。
- 参考 Shenlan 门槛：普通公开接口至少 20 次正式真实调用；核心接口以百次级功能复验、千次级性能采样为规划起点；默认 1/5/10 并发档；逐接口/场景/档位报告成功率、P50/P95/P99、吞吐、错误、资源、SQL/锁/连接和恢复；具体预算在验收计划按风险冻结。
- 核心消息场景必须覆盖重复/冲突、ACK 丢失、并发发送与踢人/禁言、Worker/节点/NATS/Redis/PostgreSQL 重启、离线新群/撤回/成员变化、游标过期和慢客户端。
- 生产级发布前验证安全、权限撤销、备份恢复、故障切换、迁移/回滚、观测/告警、SLO/容量；未测项写 `blocked`，不伪造数据或容量承诺。
- 前端和后端都遵守 [开发规范](docs/engineering/development-standards.md) 与 [验收标准](docs/engineering/acceptance-standard.md)。

## 6. 独立验收

- 最终验收由未参与实现的新独立 Subagent 执行；实现者自测不是最终结论。
- Apply 前编制验收计划；结论只能是 `passed / failed / blocked`；失败/阻塞不能被其他通过项抵消。
- 证据绑定被测 revision、环境、fixture、命令、退出码、关键输出和观察窗口；实现或环境变化后失效的旧证据必须重跑。
- `passed` 不自动授权提交、合并、发布或归档；生产操作、回滚、权限调整、删除/导出等仍需具体授权。

## 7. 命令与事实核对

- 当前遗留前端在 `dev-sphere-frontend-main`；其 `package.json` 的 `build` 为 `vue-tsc -b && vite build`（实际执行前先核对工作区与依赖）。
- 当前遗留 Java 项目根 `pom.xml` 包含多模块；不要假设全部模块可构建或测试通过，执行前核对目标模块、Maven 环境和失败。
- 目标 Rust/React 工程已创建：实际构建/测试/运行/夹具命令见 `syncwave-rust/README.md` 和 `syncwave-web/README.md`，证据见 `docs/engineering/evidence/p1-project-skeleton/20261215-s1/`。Windows PATH 未见 cargo/docker，当前验证使用 WSL Ubuntu-22.04 的 Docker/Compose 与固定 Rust 镜像；环境变化后需重跑。
- 当前用户已授权并执行 `p1-project-skeleton` S0/S1 技术地基及 Electron/微信式原创现代桌面壳；第二轮未参与实现的独立验收在严格 S1 范围判 `passed`（见证据目录 `independent-acceptance-v2.md`）。2026-12-16 用户确认下一目标为 **P1 完整核心闭环（S2–S7，含真实聊天桌面页）**，并选择先建 **P1 核心表**；详细目标/验收见 `docs/engineering/p1-core-acceptance-plan.md`。`p1-backend-foundation` 已实现服务入口骨架、P1 核心表、migrator/runtime 分权与显式迁移，并完成真实 PG 自测（证据 `docs/engineering/evidence/p1/P1-F/20261216-s1/REPORT.md`）；S2 `p1-identity-auth` 已实现真实认证后端、内部 caller/一次性票据与真实 Electron auth 页面并自测（证据 `docs/engineering/evidence/p1/S2/20261216-s1/REPORT.md`）；S3 `p1-collaboration-message` 已实现真实房间/成员/消息/已读与 Outbox 源事件并自测（证据 `docs/engineering/evidence/p1/S3/20261216-s1/REPORT.md`）；S4 `p1-realtime-delivery` 已实现真实 Outbox Worker、JetStream、单 Router、双 Gateway、租约/协议/故障注入与预算并自测（证据 `docs/engineering/evidence/p1/S4/20261216-s1/REPORT.md`）；S5 `p1-sync-recovery` 已实现真实 `/v1/sync`、history/after_change、早期撤回、`message.updated` 路由、reset/校准并自测（证据 `docs/engineering/evidence/p1/S5/20261216-s1/REPORT.md`）；S6 React 聊天页已实现并完成真实 Electron E2E 自测（证据 `docs/engineering/evidence/p1/S6/20261216-s1/REPORT.md`）；S7 最终独立验收尚未执行，不包含 Files/Notifications/Social、生产或归档授权。用户后续提出微信对齐的 IM 扩展方向（联系人/加好友/群聊发起与管理等），必须以新的 OpenSpec 变更规划后实施。桌面导航、认证页和 Windows 应用图标使用用户指定的同频蓝色波形，源图及裁切见 [品牌设计](openspec/changes/desktop-chat-reference-parity/design.md)。
- **ID 基线（2026-12-16）**：已按用户要求把目标业务 ID 从 UUID 切换为 BIGINT Sonyflake ID（`bigint-snowflake-ids` 变更，`sonyflake = 0.5.1`）；旧 UUID 开发/测试数据、token、游标、事件按“不备份、不兼容、不保留”授权作废，项目自有 DB/Redis/JetStream 已重建。Identity/Collaboration/Realtime/Outbox/Web 的实现及真实 PG/Redis/NATS/双 Gateway/预算自测见 `docs/engineering/evidence/bigint-snowflake-ids/20261216-apply/REPORT.md`；未参与实现的独立复核已执行并给出 `blocked`（见同目录 `INDEPENDENT-ACCEPTANCE.md`）。直接启动 Electron 受工作区 ACL 限制，但已验证真实打包 Electron 复制到普通 ACL 临时路径后可运行：S1 fixture 2/2、真实后端 chat smoke 1/1 通过（见 [环境注记](docs/refactor/wechat-im-parity/research/08-environment-notes.md)），完整 Electron 回归已由后续 G2/Files/Stickers 等证据接续。S7 未执行且必须在 BIGINT 基线上重新完成，旧 S1–S6 UUID 证据仅作历史。**2026-12-17 进度**：G2/pin/Files/Stickers 均已实现并 live 自测；G2 仍以 ID 变更为前置，最终独立验收/旧阻塞范围以 [最终验收计划](docs/engineering/wechat-im-parity-acceptance-plan.md) 与 Verification 证据为准。
- **微信式基础 IM 计划（2026-12-16）**：用户已授权按 [执行计划](docs/refactor/wechat-im-parity-plan.md) 自主推进微信式基础 IM（单聊/群聊、好友申请与关系、备注、群资料/群成员/角色、会话置顶、撤回、表情包、文件等）并最终审核；Phase 0 每个功能至少 3 个开源项目真实代码调研完成后才可冻结表结构/接口，新增/调整表须遵守雪花 ID、无外键、最小复用、不冗余；运行时 DML SQL 必须有代表性数据下的 EXPLAIN 与 P99 毫秒级证据，必须用真实 PostgreSQL/Redis/NATS/MinIO/Electron 测试。本轮不包含语音/视频消息与通话、消息搜索、离线推送、Social/RTC/支付等；ID 基线遗留阻塞项与旧 G2 规划在最终验收前必须处理/重修订，不能直接照旧实施。
- **无外键基线（2026-12-16）**：`im-no-foreign-keys` 已实现并自测（独立验收待最终统一复核）：Identity/Collaboration 各 `0002_remove_foreign_keys.sql` 删除 P1 全部 10 个外键，当前两库 FK=0；主键/UNIQUE/CHECK/部分唯一索引、普通索引与 runtime 授权保留，旧 `0001` 的 `REFERENCES` 文本仅作不可变历史。后续新迁移禁止外键，关系完整性由服务事务、显式依赖清理、孤儿检查与服务级负向测试保证；schema/迁移/认证/房间/消息/预算测试已更新并通过，见 [证据报告](docs/engineering/evidence/wechat-im-parity/no-foreign-keys/20261216-apply/REPORT.md)。
- **用户明确要求所有对外接口都使用真实完整业务逻辑并连接真实 PostgreSQL/Redis/NATS，禁止 mock、内存替身或固定成功结果。** 真实依赖不可用时应记录 blocked 并调查，不能用替身求绿；测试也必须覆盖真实数据库/消息/网络语义，lazy mock 只能控制局部纯函数分支。
- P1为Identity/Collaboration/Realtime与Electron内React单SPA核心聊天；S1不填fake消息/会话。Files/Notifications/Social/搜索/开放平台/治理/运营/RTC/动态后续进入；不用Garfish，renderer feature-first，既有Vue/目录不迁移。
- OpenSpec CLI 已安装（验证时使用 `openspec validate`）；任何命令失败都先调查并保留结果，不静默忽略。

## 8. 文档与提交

- 行为、契约、数据库、权限、同步或架构变化必须同步更新 OpenSpec、相关设计文档、测试与验收证据。
- 不修改无关文件、不清理用户未提交改动、不提交秘密/构建产物/生产数据；提交、推送、归档、分支变更仅在明确授权下执行。
- 文档链接使用相对路径并保持可解析；所有新增约束必须有可执行验收或明确理由，不堆无必要机制。
