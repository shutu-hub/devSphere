# 固定 Go 对照和 Electron SDK 组件清单

2026-12-21（Asia/Shanghai）。从实际运行过协议对照的两份 Windows x64 Go 二进制提取 `go version -m -json`，对应干净 LiveKit `8a74bad9688b94282ffb8f511a1f6645738886d1` 工作树和 Go 1.27.4。测试 SDK 依赖使用本地锁定的 pnpm 安装。获取过程中 `GOPROXY=off`。

原版与受保护 Go 二进制的模块图完全一致，均包含 122 个依赖。120 个直接使用原模块校验和，另两个使用 `go.mod` 中的替代模块及其校验和。`github.com/pion/ice/v4` 生效为 `github.com/livekit/ice/v4 v4.4.8-warp.5`，`github.com/pion/webrtc/v4` 生效为 `github.com/livekit/webrtc-pion/v4 v4.2.25-warp.5`。Go 的 `github.com/livekit/protocol` 固定到 `v1.56.1-0.20261215180639-74479d5d92ba`。清单绑定两份二进制哈希、各有效模块的 LICENSE/NOTICE 文件指纹及 Go 工具链许可文件指纹。 原版 build info · 受保护 build info · 编译依赖和许可文件

Node `24.24.0` 从实际安装解析 JS SDK 的普通依赖和必需 peer，清单包含 15 个组件。`livekit-client@2.26.3` 与浏览器 `@livekit/protocol@1.56.0` 声明 `Apache-2.0`。`@bufbuild/protobuf@1.10.1` 声明 `(Apache-2.0 AND BSD-3-Clause)`，该已安装包根目录只含清单、README 和 `dist`，仍需为最终分发归集对应许可文本。 SDK 组件、边和锁文件哈希

这份完整的本机对照依赖清单作为最终 SBOM 的输入。通过产品验收的 Go A 臂的镜像级组件、目标平台依赖和 Rust 底座选型仍按 1.1、1.3 整体门槛完成。 退出码

```powershell
pwsh -NoProfile -File syncwave-rust/tests/fixture/rtc-r0/collect-reference-components-windows.ps1 `
    -StockBinary $stock -ProtectedBinary $protected -EvidencePath $evidence
```
