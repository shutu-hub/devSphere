# Agent 工作台 Windows 本机验证

2026-12-19（Asia/Shanghai），同频 `refactor` 工作树基点 `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。Windows 解包版、Electron 45.7.0、Node 24.21.0（声明 24.24.0）、pnpm 10.10.0。账户和聊天夹具使用 [隔离真实 IM 栈](../../im-chat-workbench-quality/20261219-native-stack/REPORT.md)。

| 受测产物 | SHA-256 |
| --- | --- |
| `app.asar` | `5D1C584167626A818B5FAFF265B9F28C188F043EEF13B72733ED94E8C61A4A20` |
| `同频.exe` | `69382C66E069D19A79E6AA345C1767BE8B013006096F839FD82C74695CC671BA` |
| 官方 Codex App Server 0.179.0 Windows x64 | `0B2FFF4F7251CD133B451C667FE49F8E60D3D3F5F5B0B7493F128FA4869F68A1` |

## 本次证据

- `pnpm lint`、`pnpm test`、`pnpm build` 与 Windows `electron-builder --win --x64 --dir` 退出 0，Web 单测 123 项。[单测](unit.log) · [打包](pack.log)
- `node --test --test-concurrency=1 tests/agent-codex-runtime.e2e.mjs tests/agent-source-policy.e2e.mjs` 退出 0，2/2。测试确实启动官方 Windows App Server，错误哈希拒绝、不执行。经 JSONL 完成初始化、仅本地的临时 API Key 配置、临时线程、注入合成标记、查询持久线程，以及等待进程实际退出。隔离配置及日志中找不到注入的原文或明文 Key。另使用真实 Collaboration 的消息和授权读取来验证一次性来源：拒绝越房参数、陌生人、重复调用、请求中途切换账户和已清除的聊天；同一消息对其他仍有权限的成员继续可读。工具结果标记文本为参考数据。[运行日志](agent-runtime-source.log)
- `node --test tests/agent-workspace-local.e2e.mjs` 在真实包上分别验证缺少运行时、安装固定运行时两个分支。有运行时时，本机 App Server 为真实同频账号建立并列出空会话，没有执行模型回合。两个分支均检查 Windows DPAPI 密文与登出/切号隔离，验证重新打开设置不会回显 Key、390px 会话面板不溢出。[未安装分支](e2e.log) · [已安装分支](staged-runtime-e2e.log)
- 包含固定运行时的同一包串行复跑工作台、待发后持续输入、两套表情私聊/群聊和历史，总计 3/3。[回归日志](staged-desktop-regression.log)

[桌面模型设置](agent-model-settings.png) · [390px 会话面板](agent-mobile-sessions.png)

固定原生运行时按设计通过 `node scripts/stage-agent-runtime.mjs <EXE> <win-unpacked> <LICENSE>` 暂存。运行时测试使用本地合成 Key 和合成聊天内容，未做真实供应商推理，未执行外部工具，也未发送实际用户聊天记录。`AGT-RUNTIME` 的真实 BYOK、流与停止，`AGT-SOURCE` 的模型工具路径/真实来源跳转，以及 `AGT-LOAD`、`AGT-ISOLATION` 和最终独立验收仍待验证。实测供应商用例为 `tests/agent-workspace-provider.e2e.mjs`，需要单独明确授权的 `SYNCWAVE_TEST_AGENT_OPENAI_KEY` 与可用模型。

补跑 `node --test tests/agent-source-policy.e2e.mjs`，对真实 Collaboration/PostgreSQL 的私聊和群聊来源共 2/2 通过。新增断言覆盖持久消息撤回、移除群成员后读取拒绝、超出 16 KiB 的序列化工具结果、60 秒过期以及重新授权读取。同一群的仍有权限成员保持可读。[实测日志](source-lifecycle-e2e.log)

`tests/agent-workspace-load.e2e.mjs` 已通过语法和 ESLint 检查。该入口按专用桌面账户采样 20 次串行完成、21 次三会话并发完成和 20 次真实增量后停止，另断言 10 次第四会话提交返回限额错误。记录 renderer 收到首条增量、实际停止确认与终态分布，只输出状态及耗时。当前测试未执行供应商请求；`AGT-LOAD` 仍等待凭据授权，来源工具耗时和其它冻结验收子场景分别记录。

新包补验模型设置、来源选择和会话抽屉的键盘焦点。旧包在保存模型设置后未把焦点还给入口，新包修复三处焦点随弹窗关闭归还。打包测试从真实群聊读取合成消息，在 1280、960、390 px 以键盘完成选择、确认和移除，用弹窗动画结束后的颜色检查 ≥4.5:1，无横向溢出。验证本地密钥隔离、重新登录和 390 px 会话抽屉。测试退出 0，固定运行时的哈希与前一包一致。[旧包失败](agent-focus-baseline.log) · [动画尚未结束时的对照](agent-focus-final.log) · [打包](agent-focus-pack.log) · [新版通过](agent-focus-steady.log) · [新版校验和](focus-package-sha256.json)

[1280 px](focus-agent-source-1280.png) · [960 px](focus-agent-source-960.png) · [390 px](focus-agent-source-390.png) · [会话抽屉](focus-agent-mobile-sessions.png)
