# Tasks

## 1. 聊天主链与工作台

- [x] 1.1 为提交待发后持续输入、保留新草稿及恢复路径建立针对性失败测试。更新 composer 和待发提交时序，验证真实打包 `CHAT-UI` 的待发子场景。[原生真实栈](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-native-stack/REPORT.md)
- [x] 1.2 复用最终协议和 `send-status`，完成客户端合并、断线恢复和权威状态展示，处理 64 KiB 编码边界。运行 `CHAT-STATE`、`CHAT-SIZE`。[打包版四源时序](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#四类事件的打包版顺序矩阵)
- [x] 1.3 完成宽/窄屏输入与媒体、历史锚点、未读、焦点等细节，复跑 `CHAT-UI`。[Windows 打包回归](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-capacity-500/REPORT.md#独立测量消息行后的打包复验)

## 2. 表情套装

- [x] 2.1 固定两套素材来源，取得合适源资产、转码、生成许可和哈希清单；验收资产大小/格式和可重复性。见 [素材与生成方法](../../../syncwave-rust/deploy/sticker-packs/fluent-v1/README.md)。
- [x] 2.2 实现 Files 目录/装载和授权，Collaboration 复用现有贴图文件消息生命周期。测试允许/拒绝/撤下与历史权限。[原生真实栈](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-native-stack/REPORT.md)
- [x] 2.3 接入原选择器、搜索和预览，保留个人与最近；结束 `CHAT-STICKER` 真依赖和 Electron 回归。[原生真实栈](../../../docs/engineering/evidence/im-chat-workbench-quality/20261219-native-stack/REPORT.md)

## 3. 容量与独立验证

- [ ] 3.1 在隔离最终协议拓扑跑 `CHAT-A/B`、`CHAT-S`，分析锁、队列、连接与资源，按证据迭代。
- [ ] 3.2 完成 `CHAT-FAULT` 并在最终候选补齐全部回归、截图、原始指标、容量边界与运行指引。
- [ ] 3.3 由独立 Subagent 验收并复验报告。任何失败按原因修复并重跑受影响阶段。
