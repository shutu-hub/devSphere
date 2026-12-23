# Windows TURN/TLS 自测

2026-12-20（Asia/Shanghai）。测试使用两个实际打包的同频 Windows 实例、受保护 Go LiveKit 的内置 TURN、真实 Identity、Collaboration、PostgreSQL、Redis、JetStream 及双 Gateway。媒体节点绑定 `127.0.0.1:443`。桌面夹具用进程内域名映射解析 `turn.syncwave.test`，为实际 Chromium PeerConnection 选择 `relay`，并仅接受 SDK 收到的准确 `turns:` 地址。WSS 走单独的夹具叶证书和公钥指纹。TURN 叶证书由短时测试根签发，保持 Chromium 的默认证书验证。

| 场景 | 结果与证据 |
| --- | --- |
| TURN 监听 | 夹具使用显式测试根校验 TLS 监听器。实际协商 TLS 1.3，错误主机名被拒绝。桌面日志 |
| 默认 Windows 信任链缺少测试根 | 两端信令均升级到 WebSocket `101`，实际 PeerConnection 收到 TURN/TLS 配置。Chromium 两端均返回 `ERR_CERT_AUTHORITY_INVALID`，ICE 记录 `701`，观察窗口没有连接和采集。这轮的挂断步骤与自动超时相撞，整轮退出 1。桌面日志 · 环境 |
| 负向超时收尾复跑 | 新断言等待两端自动退出，再从 PostgreSQL 核对 `ended` 且 `connected_at IS NULL`。本轮夹具在桌面启动前遇到 Gateway 端口占用，退出 1。夹具已改为由 Rust 在服务实际绑定后报告端口。服务日志 · 环境 |
| 移除测试根后的完整负例 | 复用同一叶证书、Go 节点和 Windows 包。两端 WSS 升级 `101`，Chromium 均拒绝 TURN 信任链并保持零连接和零采集。正常超时后桌面控件退出，PostgreSQL 确认通话 `ended` 且 `connected_at IS NULL`。负例前后测试根均不在当前用户根存储，整轮退出 0。桌面 · 权威状态 · 环境 |
| 可信链正例 | Windows 用户批准导入指定测试根后，两个实际打包程序的音频和视频均选中 `relayProtocol=tls`，候选对收到真实流量。两端通过音频实际播放、视频解码渲染、摄像头关闭再开和退出清理。PostgreSQL 确认语音和视频各自实际接通并进入终态。桌面夹具退出 0。桌面 · 权威状态 · 环境 |
| 用户根清理 | PowerShell 证书 Provider 返回该用户根操作需要界面确认。改用 `certutil -user -delstore Root` 定向删除，Windows 用户确认后退出 0。于北京时间 18:30:10 复查当前用户根存储，指定指纹已不存在。信任存储记录 · Windows 删除日志 |

验收计划还要求独立受限网络阻断直连 UDP 和 ICE TCP，并按固定档位测质量与成功率。本机浏览器的 relay-only 用于验证客户端的证书与中继行为。
