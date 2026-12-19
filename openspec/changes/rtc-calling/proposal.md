# Proposal

## Why

同频需要把聊天中的单聊与群聊通话交付成可长期运营的 Windows 桌面能力。上游 LiveKit 提供可运行的媒体基准，同频在 Rust 中实现呼叫、权限、多端同步和恢复。

## What Changes

- 新增单聊/群聊语音、视频和屏幕共享。覆盖多端响铃、抢接、拒接、忙线、未接、群邀请与中途加入、主持人权限、设备切换、通话摘要及恢复。
- 单聊和群聊统一使用自托管 LiveKit SFU 与 TURN。先验证所有准入入口、正在转发媒体的撤权上限、企业网 TURN/TLS 和打包 Electron 互通。
- Collaboration 拥有呼叫事实与撤权，Realtime 面向设备投递，Identity 拥有会话事实，SFU 管媒体。验收要求真实依赖、故障注入、压测、长时运行、独立执行与可复查证据。
- 首个目标档为单区域 Windows x64、16 人、最多 8 路摄像头与 1 路共享。应用退出后的系统唤醒、移动端、预约、录制、SIP 和跨区级联独立规划。媒体默认链路加密；端到端加密需要独立密钥设计与验证。
- Rust SFU 替换由 [rtc-rust-sfu](../rtc-rust-sfu/proposal.md) 覆盖。

## Capabilities

### New Capabilities

- `rtc-calling`：呼叫状态、资格、实时与同步、通话记录、媒体授权和桌面体验。

### Modified Capabilities

目前无已归档能力 deltas。RTC 使用现行同频同步/协议的最终形态扩展。

## Impact

涉及 Collaboration、Identity 会话验证、Realtime Router/Gateway、Electron Main/Preload/Renderer、PostgreSQL、Redis、JetStream、自托管 LiveKit/TURN 与单独的可观察性。现有部署操作授权保持独立。范围与证据遵循 [生产架构](../../../docs/refactor/production_architecture.md) 和 [验收标准](../../../docs/engineering/acceptance-standard.md)。
