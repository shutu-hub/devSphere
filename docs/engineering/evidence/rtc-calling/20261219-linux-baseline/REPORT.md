# RTC P0 Linux 与 Windows 联调证据

2026-12-19。LiveKit `v1.14.1` / `8a74bad9688b94282ffb8f511a1f6645738886d1`。WSL2 Ubuntu-22.04，Linux amd64。所有验证在单独的 Docker 夹具运行，同频现有服务和数据不参与本报告。

| 场景 | 可复核结果 | 证据 |
|---|---|---|
| 固定 Go 1.27.4 的干净 Linux 上游 SFU 全量测试 | `go test -count=1 ./pkg/sfu/...` 退出 0，17 个有测试的包通过，9 个包无测试。第一次尝试缺失容器下载代理，已保留并终止；补齐依赖后以 `--network none` 重新执行。 | [全量输出](go-sfu-linux-offline.log)、[环境与退出码](linux-offline-environment.txt)、[初次尝试](environment.txt) |
| Windows 失败项的 Linux 重跑 | 包级 Done，FEC/统计/DownTrack 相关选择器使用 `-count=3`，退出 0。Windows 失败保留，Linux 作为服务端基准。 | [复跑输出](go-sfu-linux-fec.log) |
| 两个 LiveKit 节点、独立 Redis 和真实 Pion | 原版集成和两节点发布订阅通过。显式撤销后，两节点、三种信令形式均拒绝原始和刷新 token。12 组各测首次/恢复形式的 WSS 与 validate，且合法凭证 validate 仍成功。 | [运行环境](integration-d/environment.txt)、[集成结果](integration-d/integration.jsonl) |
| 原生撤权的控制面故障证据 | 测试在远端已收 RTP 后暂停隔离 Redis。调另一节点执行移除超时，至少 3.22 秒后接收端仍增加 RTP。此为原生机制限度的负向证据。未接入同频权威撤权事务。 | [故障输出](integration-d/integration.jsonl) |
| 真实 TURN/TLS | 客户端验证测试信任根与实际 TLS listener，强制 relay，两端 ICE 选中 relay，实际收发双向 Opus RTP（272 / 136 字节采样）。媒体包使用上游生成夹具。 | [集成结果](integration-d/integration.jsonl) |
| 出站租约原型 | 受控 2 秒租约，在 SFU 实际写入前检查发布轨道和接收席位。三轮在约 2.02 秒观察到双向拦截，排空后保持 900 ms 无新 RTP，且两方向持续统计到丢弃。 | [第一轮](lease-probe-a/integration.jsonl)、[第二轮](lease-probe-b/integration.jsonl)、[第三轮](lease-probe-c/integration.jsonl) |
| Windows Electron SDK | 同一 LiveKit 发行镜像、固定 JS SDK。两轮 Electron 45.7.0 双端选中 UDP 候选并解码视频和非零能量音频。首帧分别为 1.83 / 2.35 秒、1.88 / 1.88 秒。默认播放级检查仍失败，解码与播放分开报告。 | [UDP 第一轮](electron-h/electron-media.json)、[UDP 第二轮](electron-i/electron-media.json)、[播放失败诊断](electron-e/electron-media-failed.json) |

## 验证边界

- 生效的 Go 镜像、Redis 镜像与发布版 LiveKit image digest 都记录于运行环境。Linux 全量无补丁 overlay；双节点测试 overlay 仅注入测试，租约实验 overlay 额外包裹 paced writer，不修改研究 checkout。试验编译失败及参数传递失败保存在 integration-a/b。
- 出站租约实验使用测试注册的单次本地截止时间。它验证媒体层执行点；没有实现 Identity/Collaboration 资格签发和批量续期，以及生产拓扑下的 epoch fencing、挂起恢复和独立验收。不得将 2.02 秒记作端到端 P0 撤权通过。
- Electron fixture 通过普通 ACL 临时安装路径保留 Chromium sandbox。Windows 与 Linux 容器通过受控 loopback UDP 通信。解码证据来自 Chromium 的入站音频样本计数与非零能量、真实视频帧回调。播放验证默认仍要求实际音频输出采样，失败时记录 RMS 为零。产品实际打包、物理设备和 Windows TURN/TLS 仍待验证。夹具首帧时延不能类推产品 P95。
- 产品与 Rust 替换独立验收尚未执行。按 [RTC 验收计划](../../../rtc-acceptance-plan.md) 保留真实依赖、负向、分区、性能、24 小时 Soak 和替换回退。

## 复现

- Linux Go 基线由固定镜像和两份独立缓存卷运行。先通过容器下载环境执行 `go list -deps -test ./pkg/sfu/... ./test`，再令 `GOPROXY=off`，在 `--network none` 容器内重跑全量与定向 FEC。源目录只读。
- `pwsh -File syncwave-rust/tests/fixture/rtc-p0/run-livekit-linux.ps1 -EvidencePath <output>` 重跑原生集成。加入 `-ProbeLease` 重跑单次租约拦截。
- `pwsh -File syncwave-web/tests/rtc-p0/run-windows.ps1 -EvidencePath <output>` 重跑 Electron 播放检查。加 `-Observation decoder` 单独验收浏览器解码。夹具使用 `research/repos/rtc-p0-javascript` 中固定 `livekit-client@2.26.3`、`livekit-server-sdk@2.15.1` 和现有 Electron 45.7.0。依赖快照见 [SDK 锁](p0-sdk-lock.json)。LiveKit 仅绑定 loopback 的夹具端口。
