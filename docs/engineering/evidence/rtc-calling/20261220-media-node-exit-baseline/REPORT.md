# 受保护 Go 媒体主节点退出基线

2026-12-20（Asia/Shanghai）。两轮均在同一台 Windows 的独立 PostgreSQL、NATS 和真实 Identity/Collaboration 夹具内执行。两个受保护 Go LiveKit 节点使用各自的节点凭证。Pion 两端在 `p0-a` 双向收发 RTP 后，测试通过自己持有的进程句柄终止并回收该节点。`p0-b` 保持就绪。第二轮另运行实际 `collaboration-server`，经真实受保护节点的私网房间观测接口确认两个参与者，并在停止旧节点后以 HTTP 重复请求签发。 Go 驱动构建 · 生产服务环境

| 场景 | 旧媒体停流保守上界 | 自动接管观察 | 手工换代至新节点双向 RTP 保守上界 |
| --- | ---: | --- | ---: |
| 首轮节点退出 | 372 ms | 12,019 ms，签发 24 次仍指向 `p0-a`，代次保持 1 | 1,609 ms |
| 启用实际 Collaboration 对账进程后再次退出 | 368 ms | 12,007 ms，签发 24 次仍指向 `p0-a`，代次保持 1，对账调度时间继续推进 | 1,595 ms |

停流测量始于发起进程终止前，包含订阅端 350 ms 连续静默确认。自动观察窗口内测试不写房间放置。窗口结束后才由夹具显式将归属更新至 `p0-b`、代次更新为 2，并启动一个新的 `p0-a` 进程。两个节点都对旧凭证拒绝首次与恢复准入，重启的旧节点也拒绝新归属凭证，新节点恢复双向 RTP。手工恢复计时包含夹具写入、旧进程重启和真实媒体重新接通。 首轮 · 生产进程轮

**自动接管场景判定 `failed`。** 两轮测试命令的退出 0 代表失效基线和手工换代后的围栏断言得到实证。另一轮原有权威网络分区回归通过，旧媒体停流上界 2,321 ms，原被分区节点进程保持运行。以上是同机夹具的单场景证据。 分区回归 · 分区环境

## 后续实现边界

当前 `MediaReconciler` 在节点私网请求失败时返回不可用并留待后续轮询，现有路径会对账媒体座席和 SID。`rtc_calls.media_node_id` 与 `room_generation` 仍需由 Collaboration 在确认源节点失效、备用节点健康后，通过权威事务完成换代。既有房间锁、代次围栏、席位和会话校验、Outbox 负责版本和权限收敛。桌面当前 SDK 自动重连沿用初次授权的 `Room`，需要通过系统呼叫更新取得新代次签发的地址，并在打包客户端复验恢复。自动恢复复验从进程退出前开始计时，不执行测试 SQL 换位，由实际用户入口和远端音视频验证关闭门槛。

## 复现

在项目根目录执行。`$native` 是已验证的隔离工具链目录，`$build` 是独立 ASCII 构建目录，`$protected` 是上表环境里 SHA256 已记录的受保护媒体程序。先在固定 LiveKit `8a74bad9688b94282ffb8f511a1f6645738886d1` 的干净源码上生成 Go 探针，再启动原生依赖夹具。

```powershell
$livekit = (Resolve-Path 'research/repos/livekit').Path
$fixture = (Resolve-Path 'syncwave-rust/tests/fixture/rtc-p0').Path
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$inputs = @{
    'test/syncwave_livekit_p0_test.go' = 'livekit_p0_test.go'
    'test/syncwave_candidate_multinode_test.go' = 'candidate_multinode_test.go'
    'test/syncwave_publish_quota_test.go' = 'publish_quota_test.go'
    'test/syncwave_full_room_media_test.go' = 'full_room_media_test.go'
    'test/client/syncwave_unpublish_fixture.go' = 'unpublish_client_probe.go'
}
$replace = @{}
foreach ($entry in $inputs.GetEnumerator()) {
    $replace[(Join-Path $livekit $entry.Key)] = Join-Path $fixture $entry.Value
}
$overlay = Join-Path $build 'overlay.json'
@{Replace = $replace} | ConvertTo-Json | Set-Content -LiteralPath $overlay
$driver = Join-Path $build 'rtc-media-node-exit.exe'
go.exe -C $livekit test -mod=readonly -overlay $overlay -c -o $driver ./test
pwsh -NoProfile -File (Join-Path $fixture 'run-group-http-windows.ps1') `
    -ToolchainPath $native -ProtectedLiveKit $protected -CandidateDriver $driver `
    -MediaNodeExit -EvidencePath <新证据目录>
```
