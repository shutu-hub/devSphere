# Proposal

## Why

S1–S6 已实现并完成各阶段自测，S6 的 38 项任务级自测和真实 Electron E2E 矩阵已闭环；但 P1 的最终独立验收（S7）尚未执行，现有阶段预算主要是 1/5/10 档各 100 次功能样本，不能替代 S7 要求的多档持续负载、数据增长档、完整故障矩阵和未参与实现的新独立 Agent 签署。用户已明确选择先完成 P1 S7 独立验收，再进入 `g2-contacts-groups` 的 Apply。

## What Changes

- 建立 S7 验收执行与证据包：冻结真实本地双 Gateway + 单 Router + Outbox Worker + PostgreSQL/Redis/NATS 拓扑和最终工作区指纹；生成基线/增长数据档；运行 HTTP/WS 混合持续负载、故障注入、独立数据库终态检查和真实打包 Electron 回归。
- 对齐 [P1 核心验收计划](../../../docs/engineering/p1-core-acceptance-plan.md) §5–§9 与 [P1 执行计划](../../../docs/refactor/p1-execution-plan.md) S7-01–S7-07：覆盖并发/幂等/故障矩阵、1/5/10 每档不少于 10 分钟的持续负载、每档每核心操作至少 1000 个有效样本、增长数据档、资源/队列/PG/Outbox/JetStream/WS 观测和压力后回收。
- 只新增/修订 S7 测试夹具、运行手册、证据与独立验收报告；不新增产品功能、服务或数据表。若验收发现 P1 既定范围内的缺陷，按用户授权范围修复并重跑受影响证据；任何行为扩展另立 OpenSpec 变更。
- 当前 G2 联系人/群聊实现与 G2 证据不在本变更内；仅作为后续待办，S7 通过后才讨论 G2 Apply。

## Capabilities

### New Capabilities

无。本变更是 P1 最终验收、测试夹具和证据工作，不改变产品规格，`.openspec.yaml` 设置 `skip_specs: true`；验收合同以 P1 核心验收计划和本变更设计/任务为准。

### Modified Capabilities

无。

## Impact

- 新增 S7 种子、混合负载、故障/恢复、资源采样和证据脚本；预计位于 `syncwave-rust/tests/fixture/` 及 S7 证据目录；可能新增 S7 运行手册。
- 不修改现有迁移、业务 API、Realtime 协议和生产部署；不降低 Electron/CSP/sandbox 安全边界，不使用 mock 或固定成功响应。
- 可能在验收中发现并修复 P1 冻结范围内的缺陷；任何修复都重跑受影响证据，未通过项保持 `failed/blocked`。
- 不提交、不推送、不归档、不发布；最终独立 Agent 的 `passed/failed/blocked` 是 S7 唯一结论，不能用实现者自测、阶段通过或旧的 S2–S6 证据替代。
