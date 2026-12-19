# 联系人搜索与资料菜单自测

2026-12-18，Windows，Electron 45.7.0、pnpm 10.10.0。宿主 Node 24.21.0，项目锁定 24.24.0，打包与脚本运行有版本警告。工作区基点为 `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`，包含未提交的联系人界面更新。自测 Windows x64 解包预览标识如下。

| 文件 | SHA-256 |
| --- | --- |
| `resources/app.asar` | `0C4BC9116C00C84E062AE0237F4EA47A4490F9648FC9F691387D98C08707164B` |
| `同频.exe` | `43E641E6CF2B40998E0D542F387E64604D1A3F3FD06151C5B5BE72F4E6C3D175` |

使用本机 Identity、Collaboration、Realtime、Social 和实际 PostgreSQL、Redis、NATS。各 Electron 用例注册独立测试账号，通过真实好友关系、聊天和朋友圈动态验证界面。

| 命令或检查 | 结果 |
| --- | --- |
| `openspec validate desktop-chat-reference-parity --strict` | 退出 0 |
| `pnpm --dir syncwave-web lint`、`pnpm --dir syncwave-web test` | 退出 0，单元测试 118 项通过 |
| `pnpm --dir syncwave-web pack:dir` | 退出 0，含 TypeScript 检查。[打包日志](pack.log) |
| 从 `syncwave-web` 运行 `node --test --test-concurrency=1 tests/desktop-workspaces.e2e.mjs tests/chat-contacts.e2e.mjs tests/moments-privacy.e2e.mjs tests/moments-relations.e2e.mjs`，将 `SYNCWAVE_TEST_EXECUTABLE` 设为上表打包应用 | 退出 0，4 项通过，约 54 秒。验证键盘操作、关闭后焦点、备注保存、解除好友、拉黑和两项朋友圈权限生效。[运行日志](workspaces.log) |
| 同一应用复跑 `node --test tests/desktop-workspaces.e2e.mjs` | 退出 0，约 12 秒。增加搜索框焦点环和资料页、菜单、窄屏权限弹窗的文字对比度断言（≥4.5:1）。[运行日志](visual-check.log) |

[联系人资料](contacts-wide.png) · [更多操作](contacts-menu.png) · [390px 朋友圈权限](contact-privacy-390.png)
