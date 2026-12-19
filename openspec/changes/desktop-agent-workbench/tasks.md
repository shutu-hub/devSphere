# Tasks

## 1. 源码与运行原型复核

- [x] 1.1 固定上游 Goose、Codex 及 Go ADK 参考源码、许可证、工具/会话/上下文取舍。核对 Windows 可执行发布物、调用契约和固定依赖。见 [Windows 运行时对照](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-runtime-review/REPORT.md)。
- [ ] 1.2 运行 `AGT-RUNTIME` 验证 BYOK、真实流、恢复和工具约束，记录实测后选择唯一正式运行时。首选不通过时验证替代并记录分歧。

## 2. Rust 运行时边界、消息工具与宿主

- [ ] 2.1 实现隔离进程与 IPC 适配、会话与回合事件、取消/续聊、凭据保护和账号边界，完成真实负向与进程生命周期测试。
- [ ] 2.2 实现 `read_selected_messages` 与受权来源跳转。通过真实 Collaboration 测试出站范围、撤销、过期、权限与审计规范。

## 3. 桌面工作区与真实验收

- [x] 3.1 实现独立 Agent 工作区、配置、流式工具状态、来源选择/同意、错误恢复、账号切换与窄屏。用现有 shadcn 与安全基线。[打包版与实际来源 UI](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/REPORT.md)
- [ ] 3.2 执行 `AGT-UI`、`AGT-SOURCE`、`AGT-LOAD` 与 `AGT-ISOLATION`，跟踪期间发现的问题并复验。
- [ ] 3.3 更新证据索引与运行指引，由未参与实现的独立 Subagent 执行最终验收。
