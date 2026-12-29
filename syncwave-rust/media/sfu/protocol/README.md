# 媒体信令协议依赖

`build.rs` 从 `livekit.pb` 生成 Rust 信令类型。该描述符包含 `github.com/livekit/protocol v1.56.1-0.20261215180639-74479d5d92ba` 的 RTC、RoomService 与传递依赖，导出时使用 `research/repos/livekit` 中的固定提交 `8a74bad9688b94282ffb8f511a1f6645738886d1`。第三方归属见 [NOTICE](NOTICE) 和 [LICENSE](LICENSE)。

```powershell
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$export = (Resolve-Path 'syncwave-rust/media/sfu/protocol/export.go').Path
$target = Join-Path (Split-Path -Parent $export) 'livekit.pb'
go.exe -C research/repos/livekit run -mod=readonly $export $target
Get-FileHash -LiteralPath $target
```
