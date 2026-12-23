# RTC P1 Windows 来电提示与活动快照自测

2026-12-19 至 2026-12-20（Asia/Shanghai）。使用本轮工作树构建的 Electron 45.7.0 Windows x64 目录包。测试通过新建隔离网络连接真实 Identity、Collaboration、Outbox、RTC Router、双 Gateway、PostgreSQL、Redis、JetStream。三个应用入口由 Docker 临时分配 Windows loopback 端口。用户资料目录和夹具协调目录为本次测试专用。

| 项目 | 实测 |
|---|---|
| IPC 权限失败基线 | 旧 IPC 白名单拒绝 `/v1/calls/active`。更新后仅放行本阶段活动读和真实拒绝命令，测试拒绝超限分页、非法游标、额外身份字段、内部投递接口和媒体动作。失败记录 · 通过记录 |
| 版本与快照竞争 | 验证旧版本、重复事件、终态、已移除条目、晚到快照、不完整分页、另一个设备接听、真实拒绝确认的本地归并规则。确认来电不会越过服务器响铃截止或本地证据新鲜期。测试 |
| 真实 Windows WS 来电和拒绝 | 在打包应用实际登录，收到真实 WS 语音来电并呈现可访问的来电提示。拒绝按钮高度至少 44px，键盘执行拒绝后焦点返回主导航。PostgreSQL 核实受邀席位转为 `declined`。Windows 测试 · 真实后端 |
| 真正漏投与自动快照 | 实际停止 RTC Router，保留 Windows 应用、Gateway、Outbox 及数据库运行。发起视频邀请，桌面仍由独立校准读到并展示，实测未收该视频 WS 帧。实际拒绝经 PostgreSQL 确认。Windows 测试 · 真实后端 |
| 登出与换号 | 在另一次真实邀请仍存在时从设置登出，来电提示撤下且旧 IPC 令牌边界返回 401。另一账号登录后活动列表为空、无旧提示。后端确认原账号的邀请此时仍为 `invited`。Windows 测试 · 真实后端 |

打包、类型检查、22 项定向 Node 测试和变更文件 lint 通过。Windows CLI Node 为 24.21.0，工程声明 24.24.0。最终产物哈希见隔离 运行清单。独立 RTC 数据的唯一缓存位于 TanStack Query，关联当前 ChatSession。此阶段验收来电提示与真实控制命令，媒体接听、提示音、设备采集、播放、TURN/TLS 与最终独立验收继续按 [验收计划](../../../rtc-acceptance-plan.md) 执行。

扩展换号验收时，抢先禁用原生按钮使键盘焦点有时先掉到页面。改为保留请求进行中的焦点并在移除时恢复到导航，重新打包后整轮通过。回归失败 · 最终打包 · 类型检查 · 定向 Node 测试 · 最终 Lint · 端口固定冲突 · 夹具依赖更正

```powershell
pnpm --dir syncwave-web pack:dir "--config.directories.output=<isolated-package-directory>"
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -DesktopRtcExecutable <packaged-executable> -EvidencePath <desktop-evidence>
```
