# R0 Chromium 临时配置目录的可信 TURN/TLS 验证

2026-12-21（Asia/Shanghai）。固定 Chromium `159.0.8154.60`、Node `24.24.0`、`str0m 0.26.0`、`webrtc-rs/rtc 0.21.4` 和真实 Pion TURN。使用新生成的短期测试根和 `turn.syncwave.test` 叶证书。测试脚本确认签发私钥已清除，再用 Chromium 实际验证叶证书。 证书资料 · 叶证书校验 · 版本与输入

可信用例先让 Chromium 初始化一次性配置目录的 `ServerCertificate` 数据库。空目录导航实际返回 `ERR_CERT_AUTHORITY_INVALID`。关闭浏览器后，夹具检查浏览器创建的 SQLite schema 版本，再写入一条指向测试主机名的根证书。重启沿用该目录。此路径使用 Chromium `159.0.8154.60` 的 `components/server_certificate_database/server_certificate_database.proto` 和 `chrome/browser/net/profile_network_context_service.cc` 中的配置目录证书加载规则。两个 Windows 根存储均在每轮开始和结束核对测试指纹不存在。 [目录级信任代码](../../../../../syncwave-web/tests/rtc-p0/chromium-fixture-trust.mjs) · 首轮信任记录 · 复轮信任记录

| 用例 | 结果 |
| --- | --- |
| 先 `str0m` 后 `rtc` | 2/2，发布端、订阅端及订阅端 ICE 重启后均实际选中 `relayProtocol=tls`，Pion 分配 20 次，运行退出 0。 浏览器结果 · TURN 日志 |
| 先 `rtc` 后 `str0m` | 2/2，两个真实媒体终端在新 ICE 代次继续解码并最终排空，Pion 分配 20 次，运行退出 0。 浏览器结果 · TURN 日志 |
| 清理后使用同一叶证书 | 两套底座共四个浏览器媒体端点均报告 ICE 701，无选中候选对、无 RTP；Pion 分配 0 次。 拒绝结果 · TURN 日志 |

四个可信用例在订阅端 ICE 重启后至少新增 **25,920 个非掩蔽 Opus 样本、13 个 VP8 解码帧及 14 个呈现帧**。开始和恢复时的实际中继协议均为 TLS。每轮正常清理时校验临时 Chromium 配置目录已删除。Pion 关闭连接时的 `closeNotify` 警告保留在日志。 退出码 · 拒绝轮的根存储核对

全部需要证书的用例完成后删除了临时叶证书私钥。复查两个 Windows 根存储和测试签发私钥，确认测试指纹和私钥均已清理。 最终清理

反序可信轮对相同原生夹具采集了进程资源，`rtc` 16 个采样点中 RSS 峰值 14.76 MiB，`str0m` 11 个采样点中峰值 17.36 MiB。两者各在同一二进制的独立进程里运行，采样窗口长度略有差异。正式资源比较使用 R2 的配对负载。 资源样本

原有 Windows 根存储负例和受限网络门禁继续保留。本次链路采用本机回环与临时 Chromium 信任目录。 [既有负例](../20261220-r0-turn-tls/REPORT.md)

## 复现

先用 `new-turn-test-certificate-windows.ps1` 生成隔离证书。`$cert` 指向该次目录，`$thumb` 为其 `certificate.txt` 中的指纹。

```powershell
$fixture = 'syncwave-rust/tests/fixture/rtc-r0/run-browser-turn-tls-windows.ps1'
pwsh -NoProfile -File $fixture -ChromiumExecutable $chrome -PeerExecutable $peer `
    -CertificateDirectory $cert -Thumbprint $thumb -EvidencePath $positive -Mode profile-trusted
pwsh -NoProfile -File $fixture -ChromiumExecutable $chrome -PeerExecutable $peer `
    -CertificateDirectory $cert -Thumbprint $thumb -EvidencePath $positiveReverse -Mode profile-trusted -ReverseOrder
pwsh -NoProfile -File $fixture -ChromiumExecutable $chrome -PeerExecutable $peer `
    -CertificateDirectory $cert -Thumbprint $thumb -EvidencePath $negative -Mode reject
```
