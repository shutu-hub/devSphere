# R0 Windows TURN/TLS 证书拒绝

2026-12-20（Asia/Shanghai）。Windows Chromium `159.0.8154.60` 使用默认信任，发布端与订阅端分别建立真实 WebRTC PeerConnection，强制 relay-only。外部 Pion TURN 在 IPv4 loopback 用真实 TLS 监听和实际凭证，向各候选 Rust 节点提供中继。只在浏览器进程内将 `turn.syncwave.test` 解析到 loopback。Windows 用户级和计算机级根存储在本轮前后均确认不存在测试指纹。 环境 · 哈希 · 退出状态

复用了 [同频 Go/TURN 验收](../../rtc-calling/20261220-windows-turn-tls/REPORT.md) 的叶证书和同一测试根 `651103838DFB87A6C2346747949AA7462DED01A0`。用显式 CA 文件与主机名单独验证叶证书成功。测试根的签发私钥仍已移除。 叶证书校验

负例两套候选均完成。两次独立 Chromium 导航返回 `net::ERR_CERT_AUTHORITY_INVALID`。四个真实 ICE 端点均报告 `701`，无选中候选对、无 RTP，Rust 转发计数保持零。Pion 观察到 18 次证书呈交与 TLS 证书错误，TURN 分配数为 0。 浏览器原始数据 · Pion 原始数据

[Windows 复现脚本](../../../../../syncwave-rust/tests/fixture/rtc-r0/run-browser-turn-tls-windows.ps1) 默认执行证书拒绝。用该入口复跑两候选均通过，用户级根和计算机级根前后保持缺失。TURN/TCP 双候选回归也通过。 复测退出状态 · 候选浏览器复测 · 信任存储日志 · TURN/TCP 回归

可信正例仍待运行。正例需要 Chromium 实际选中 `relayProtocol=tls` 并双端解码、重启和排空，运行后按指纹清除临时用户级根并再验拒绝。独立受限网络继续按产品验收计划执行。
