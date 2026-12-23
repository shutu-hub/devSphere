# Windows 选屏共享自测

2026-12-20（Asia/Shanghai）。共享入口使用真实 Windows `desktopCapturer`，当前主 frame 完成真实媒体授权后读取来源列表。用户选择可见来源后重新复验授权，选定对象只用于五秒内的一次原生视频捕获请求。采集权限校验主 frame、客户端手势、视频来源与有效期。SDK 发布 `screen_share` 轨并受媒体节点额度限制。

| 项目 | 证据 |
|---|---|
| 负向验证 | 33 项定向 Node 测试通过，其中显示权限测试覆盖手势缺失、混入音频、错误 frame 和非视频请求。已有 IPC、安全和音视频单项权限继续通过。日志 |
| 真实包失败基线 | 同轮语音及视频轨道分别进入真实 SDK 路径。首次共享联调发现摄像头操作尚未返回时，公用等待状态阻塞了共享按钮。改为每种控制分别管理等待状态，离开优先。失败记录 |
| 平台许可失败与修复 | 在焦点和用户手势有效的主 frame，Windows `getDisplayMedia` 仍返回 `NotAllowedError`。在现有通用权限检查/请求上增加已选来源和有效期判断，并保留显示处理器的独立单次检查，重新打包通过。失败记录 · 最终联调 |
| 选定窗口、实际解码、停止 | 拒绝未列举的伪造来源。用户在打包应用选择真实夹具窗口，另一端共享视频读到该窗口的绿色标记像素，同时摄像头轨道仍播放。停止按钮取消共享发布，远端共享轨撤下，Windows 的显示采集轨进入 `ended`，摄像头继续解码。端到端 · 服务链路 |

验证只选夹具主动创建的独立 Windows 窗口。此次同轮重跑了 Windows 双端语音、视频和实时授权。最终 Windows 产物摘要见 运行环境，媒体服务器由 固定 Go 候选 构建。最终代码的 33 项定向 Node 测试 和 变更文件 lint 通过。生产容量、实体设备、可信 TURN/TLS 与独立验收按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 执行。

```powershell
pnpm --dir syncwave-web pack:dir "--config.directories.output=<isolated-package-directory>"
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -CallCommands -CallReads -CallEvents -CallDelivery -CallRealtime -DesktopRtcExecutable <packaged-executable> -DesktopRtcAudio -DesktopRtcVideo -DesktopRtcShare -EvidencePath <share-evidence>
```
