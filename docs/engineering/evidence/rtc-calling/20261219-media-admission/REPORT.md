# RTC P0 凭证签发与 LiveKit 入会自测

2026-12-19。真实 Identity、Collaboration PostgreSQL、Redis、JetStream，固定 LiveKit v1.14.1 源码、Go 1.27.4 与 Rust 1.93.0。Go 探针只在隔离网络使用本次测试密钥，签发通过真实业务接口和会话查询。测试事务放置席位，P1 用户命令仍待实现。

| 验证 | 实测 |
|---|---|
| 签发失败基线 | 业务服务迁移成功，测试席位有效，新增签发路径返回 404，断言要求 200。日志 |
| 真实签发 | 独立集群通过有效场景，签发有 WSS 地址、最多 30 秒且限定席位，音频凭证只含麦克风来源，视频含摄像头和麦克风。检查无缓存、同账号其他设备、旧成员 epoch 和注销拒绝。环境 · 日志 |
| LiveKit 入会失败基线 | 原版信令入口接受签发凭证和真实 LiveKit 刷新凭证。实际 Identity 注销后，未接入权威门禁的信令在 12 个测试组合仍返回 101，期望拒绝。环境 · 日志 |
| 权威端可达 | 加入门禁后，验证过的原凭证和真实刷新凭证在注销后，12 组信令握手和对应 12 组 validate 均得到 403，进程退出 0。环境 · 日志 |
| 切断权威连接 | 截断实际节点到权威服务的 TCP 路径，注销后同组信令和 validate 均得到 503，进程退出 0。环境 · 日志 |
| 原双向媒体回归 | 新签发实现和 overlay 同时存在时，已连接媒体的真实注销停流上界为 807 毫秒。环境 · 日志 |

入会矩阵为原签发与刷新两类凭证、v0、v0 结构化、v1 三种格式以及初连/完整重连的普通加入和带标志的恢复加入。两类凭证在撤权前都经真实 LiveKit 验证，v1 有真实 Pion 连接及服务器刷新。故障实验关闭真实控制转发路径，未替换权威服务结果；节点无法核对时拒绝。

候选门禁只编入测试 overlay。测试 WSS URL 形状和实际本地 LiveKit 信令分开验证，未证实部署 TLS、外部入口锁定、媒体节点自动分配或多节点集群一致性。较早复跑发生过 WSL 路径和 Identity 启动连接异常，均保留结果，最终使用独立新集群重跑。

复现为 `pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-identity-status.ps1 -LeaseChecks -AdmissionProbe -EvidencePath <output>`。追加 `-MediaPartition` 切断控制 TCP，或用 `-MediaProbe` 代替 `-AdmissionProbe` 跑已连接媒体回归。

## 打包 Windows 播放夹具

两实例以独立用户配置启动，确认 Electron `isPackaged=true`、资源路径确为临时打包目录，保持 sandbox、context isolation 和 Web 安全。两端用真实 LiveKit 发布和订阅，通过两个应用进程的对应 WASAPI 渲染会话只读测量音量峰值。生成信号音量为 5%，静音验证与每个应用对应的会话信号确实消失。

- 打包解码基线：UDP、双端实际视频渲染、音频采样解码均通过。
- 输出首轮 与 输出复跑：两个音频会话正常播放时的峰值分别约 0.01016、0.01010，静音后均为 0.0000000003。两次实际退出 0。初次输出尝试的 Chromium 能量未按 5% 渲染增益归一，失败诊断保存在 输出初次失败，改为同源信号阈值归一后再跑原生门槛。

输入来自两端的合成媒体，输出证据为 Windows 渲染会话实测。本机一个活动输出端点，零活动录音端点。该夹具未代替同频产品安装包，也未覆盖物理摄像头、麦克风、听感、受信任证书的 Windows TURN/TLS 或目标容量。

复现为 `pwsh -NoProfile -File syncwave-web/tests/rtc-p0/run-windows.ps1 -Packaged -Observation windows-output -EvidencePath <output>`。
