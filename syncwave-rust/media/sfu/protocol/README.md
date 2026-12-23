# LiveKit 协议描述符

`livekit.pb` 是从真实 `github.com/livekit/protocol v1.56.1-0.20261215180639-74479d5d92ba` 的 `livekit_rtc.proto`、`livekit_room.proto` 及传递依赖导出的确定性 `FileDescriptorSet`。导出输入对应 `research/repos/livekit` 的 `8a74bad9688b94282ffb8f511a1f6645738886d1`。随附原版模块许可与声明。`build.rs` 读取描述符生成 Rust codec。

```powershell
$env:GOTOOLCHAIN = 'go1.27.4'
$env:GOPROXY = 'off'
$export = (Resolve-Path 'syncwave-rust/media/sfu/protocol/export.go').Path
$target = Join-Path (Split-Path -Parent $export) 'livekit.pb'
go.exe -C research/repos/livekit run -mod=readonly $export $target
Get-FileHash -LiteralPath $target
```
