# Tasks

## 1. 源码与运行原型复核

- [x] 1.1 固定上游 Goose、Codex 及 Go ADK 参考源码、许可证、工具/会话/上下文取舍。核对 Windows 可执行发布物、调用契约和固定依赖。见 [Windows 运行时对照](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-runtime-review/REPORT.md)。
- [x] 1.2 运行 `AGT-RUNTIME` 验证 BYOK、真实流、停止、退出、恢复、供应商失败和工具约束。根据 Windows 实测选择固定版 Codex App Server 0.179.0 作为唯一打包运行时。见[运行时选择与证据](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/REPORT.md#运行时选择与会话删除)。

## 2. Rust 运行时边界、消息工具与宿主

- [x] 2.1 实现隔离进程与 IPC 适配、会话与回合事件、取消/续聊、凭据保护和账号边界。验证真实 Windows 包的进程启停、续聊、账号与 DPAPI 隔离、真实流式停止及并发拒绝。[Windows 包与回合证据](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/REPORT.md#正式-windows-包恢复后复验)
- [x] 2.2 实现 `read_selected_messages` 与受权来源跳转。真实 Collaboration 的范围、撤销、过期和权限已复验，新 Windows 包通过真实模型工具、来源引用和脱敏审计复验。[原生与包验证据](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/REPORT.md#正式-windows-包恢复后复验)
- [x] 2.3 以账号 SQLite 持有普通会话与完成的问答，完成两种回合的临时线程隔离。Windows 实包验证分页、删除、重启、重复请求、角色顺序、空普通工具列表、唯一来源工具、停止及源数据不落盘。回归证据

## 3. 桌面工作区与真实验收

- [x] 3.1 实现独立 Agent 工作区、配置、流式工具状态、来源选择/同意、错误恢复、账号切换与窄屏。用现有 shadcn 与安全基线。[打包版与实际来源 UI](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/REPORT.md)
- [x] 3.2 执行 `AGT-UI`、`AGT-SOURCE`、`AGT-LOAD` 与 `AGT-ISOLATION` 并复验。固定中转包在 600 秒混合 S 中完成 20 次串行、60 次三会话并行和 20 次首增量后停止，记录了前台可见帧、同窗进程及实际配额响应。两次 HTTP 200 均无可识别的配额头。回环复验 401/429/503 和断网的同候选证据继续有效。[实际运行与证据索引](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/REPORT.md#2026-12-21-真实中转可见计时和同窗资源)
- [x] 3.3 更新证据索引与运行指引，并由未参与实现的独立 Subagent 验收。2026-12-21 独立结论为 `passed`，限定在冻结的 Windows Agent 工作台用例。混合窗口的独立 IM B5/B10 结果另按聊天容量验收处理。前轮 `failed` 与 `blocked` 报告保留。[最新独立验收](../../../docs/engineering/evidence/desktop-agent-workbench/20261219-local-desktop/INDEPENDENT-ACCEPTANCE-20261221-RELAY-TIMING.md)
