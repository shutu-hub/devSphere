# 聊天工作台第一轮实现与验证

2026-12-19，Windows PowerShell，分支 `refactor`，工作树基点 `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`，本轮源码未提交。Node 24.21.0，项目声明 24.24.0；pnpm 10.10.0；Electron 45.7.0。真实账号只使用临时生成的专用测试账号。

## 可复跑结果

| 命令或检查 | 结果 |
| --- | --- |
| `openspec validate im-chat-workbench-quality --strict`、`openspec validate desktop-agent-workbench --strict` | 退出 0 |
| `pnpm --dir syncwave-web typecheck`、`lint`、`test` | 退出 0，122 项测试通过，覆盖最终 created 元数据、队列状态形状和窄 IPC |
| `pnpm build`，随后 `pnpm exec electron-builder --win --x64 --dir`，使用已安装锁定 Electron 的本地分发目录 | 退出 0。[构建日志](build.log) [Windows 打包日志](pack.log) |
| 解包 Windows `node --test '--test-name-pattern=real IndexedDB failure\|composer accepts a new draft' tests/chat-pending.e2e.mjs` | 退出 1（1 通过、1 失败）。IndexedDB 失败仍保留草稿。旧包在“输入框应保持可用”处失败，候选包已通过该断言、后续新草稿保留和两次 HTTP 200 接受。收发用例随后失败于 API 历史缺少消息，未完成端到端恢复。[最新包 E2E](e2e.log) |
| Fluent 素材检查 | 两套各 12 张 PNG，Pillow 完整解码，单张不超过 512 px、512 KiB，SHA-256 全部一致且互异。使用同一固定上游重新生成清单，SHA-256 `078DE05CCEB2C2E82424FF1ADB4AEFA4F6644F3611E61659EDF86250F29CAFB4`。[素材目录](../../../../../syncwave-rust/deploy/sticker-packs/fluent-v1/README.md) |

Windows 候选包 `app.asar` SHA-256 `2343EE874FD8C58B4912104AA64F9839602624E50374A17526D71B7131D3F0BE`，`同频.exe` SHA-256 `D3B2CF4DE4E97D7ECFED70473BA03A9C27BA5852606F1E126E6FD14F454897BB`。

## 当前环境与下一项证据

- 本机 17001、17002、17003、17005、17006 就绪探针返回 200。第二 Gateway 17004 和直连 JetStream 24222 拒绝连接，Collaboration 当前公开入口 `send-status` 返回 404。`CHAT-STATE` 当前失败出现在官方历史读取前，尚未定位阶段 worker/持久化具体断点。
- 候选代码增加 `send-status` 与按序号受权回读，解耦本地提交与 HTTP 等待，按最终 v5 增加 `message.created.metadata` 验证，统一 64 KiB 内容和 512 KiB 编码消息上限。Rust 消息流和边界断言已更新，尚未以新的 Rust/NATS 二进制配置实测。
- 现有 live 未切换。等待使用有当前二进制、正确 JetStream 和双 Gateway 的隔离环境，再完整验证发送、最大消息、故障恢复、500 在线设备与 50 发送者。表情包当前完成生成和授权准备，正式 Files 目录、装载、授权及发送回归未完成。

[设计](../../../../../openspec/changes/im-chat-workbench-quality/design.md) · [验收计划](../../../../../openspec/changes/im-chat-workbench-quality/acceptance.md)
