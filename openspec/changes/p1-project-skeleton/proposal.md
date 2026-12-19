# Proposal

## Why

架构文档已经收敛，但当前仍没有目标 Rust/React 工程。下一步先交付可构建、可运行、依赖状态真实可观测的工程地基，让后续身份、消息与实时链路在真实环境中逐段实施，而不是一次铺满假业务服务或通用框架。

## What Changes

- 规划在现有 `refactor` 分支新增 `syncwave-rust/` 与 `syncwave-web/`，保留遗留 Java/Vue 原目录，不改名、迁移或切换生产入口。
- 第一阶段建立 Rust workspace、必要配置/日志/错误基础、三个服务技术健康入口，以及Electron Windows桌面壳内的React单SPA；微信式导航/会话/主区采用原创年轻现代视觉，只有真实技术状态/会话空态，不生成假成功业务。
- 建立本地 PostgreSQL、Redis、NATS JetStream/Core NATS Compose 和隔离测试夹具，按服务声明依赖/账号/资源预算；健康检查使用真实客户端且一次执行，无默认 retry/sync/补偿。
- 建立构建/lint/测试注册、环境示例、锁文件、启动/退出/故障检查和阶段专项验收计划；真实依赖不可用时如实 blocked，不以 mock 或空跑证明通过。
- P1 全阶段路线见 [执行计划](../../../docs/refactor/p1-execution-plan.md)，本 change 只覆盖 S0/S1 的工程骨架；后续业务阶段分别冻结其合同与验收预算，不在本轮预创建所有 change。

## Capabilities

### New Capabilities

- `project-skeleton`：可重现的 Rust/React 技术骨架、真实依赖健康检查、安全配置、受控启动退出及可执行验证入口。

### Modified Capabilities

无已归档主规格修改。参考已有 `production-im-foundation` 规划 delta 的 owner、正常路径与验收约束；本 change 不替代消息/同步/权限业务规格。

## Impact

- 未来实施新增两个目标工程目录、开发 Compose、技术健康接口与阶段运行文档；不修改遗留业务或已有生产部署。
- 上一请求已编制规划；用户现已明确要求按计划执行并改用Electron桌面端，授权本change的S0/S1实现及桌面打包。新增 [桌面UI合同](../../../docs/engineering/desktop-ui-design-contract.md)，不扩展到S2–S7聊天业务或生产切换/提交/归档。
- 工具链现状：本次 PATH 可见 Node `v24.24.0`、pnpm `10.10.0`、Git/OpenSpec；未在 PATH 发现 cargo/rustc/docker，不等于已证明未安装。实际构建和真实 Compose 验收前必须解决该先决条件。
- 架构与职责参考 [P1设计](../../../docs/refactor/core-message-skeleton-design.md)、[精炼提示词](../../../docs/engineering/lean-design-prompt.md)、[开发规范](../../../docs/engineering/development-standards.md)、[验收标准](../../../docs/engineering/acceptance-standard.md)。实施依据为本次用户明确请求，不由工件存在自动授权；缺真实环境仍保留blocked。
