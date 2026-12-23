# 媒体签发的访问令牌边界

弱网重跑第 381 通真实发起、接听和首次媒体授权成功，双方 WSS、ICE 和 PeerConnection 接通。双方在开启麦克风时再次向 Collaboration 请求媒体授权，两次均返回 403，采集未开始；随后双方访问令牌刷新返回 200。呼叫实际曾接通，退出后账号槽清零，该试次缺首音。原回执只保留 HTTP 状态，无法对该次响应的内部授权拒绝分支定因。 第 381 通的时间线

复核签发源码发现一处可确定的边界。Identity 用完整时间精度核对访问令牌，JWT 使用秒精度。当访问令牌仍在本秒内有效，签发上限向下取整后可能与 `nbf` 相同。旧实现把这一分支与席位无权一并返回 403，Main 的已有 401 单次刷新路径无法启动。现仅在所有原权威核对通过、但已无可用 JWT 时窗时返回 401。真实席位、设备、节点或关系拒绝继续 fail-closed。签发从未超过 30 秒或当前 access token 有效期，媒体租约检查沿用原路径。

## 验证

固定 Windows Rust 工具链编译 Collaboration 单测。两个用例通过，分别断言同秒残余时间归类为可刷新的访问边界，以及实际签发同时受媒体 TTL 和 access token 到期约束。首次链接在含非 ASCII 用户名的默认临时目录无法读取符号文件；切换到隔离工具链下的 ASCII 临时目录后通过。 首次链接结果 · 单测结果

追加真实 HTTP 回归夹具 `-MediaExpiryBoundary`。它只给刚通过媒体授权的 fixture 用户设置本秒 `900 ms` 处到期，发起真正的媒体授权请求，通过 PostgreSQL 时钟核对响应在完整精度到期之前，再断言 401。随后经过真实 Identity 刷新，再用原设备和席位请求媒体授权，预期成功。已有错误设备的 403 断言仍在。当前 2,000 通弱网重跑继续使用启动时固定的旧版，HTTP 回归及修订后的真实双端运行继续单独取证。原视频断发与第 130 通 WSS 首帧前失败继续追踪。

后续真实 HTTP 回归退出码为 0。在 PostgreSQL 报告完整精度还剩 844 ms 时，真实媒体授权返回 401。Identity 刷新后，同一设备和席位成功获取授权。错误设备的 403 和原呼叫命令检查同时通过。2,000 通弱网重跑仍绑定其原构建。 环境 · 原始日志

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-p0/run-group-http-windows.ps1 `
    -ToolchainPath $native -MediaExpiryBoundary -EvidencePath $run
```
