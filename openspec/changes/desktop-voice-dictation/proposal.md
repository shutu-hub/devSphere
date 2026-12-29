# Proposal

## Why

用户需要用快捷键把口语直接转成聊天草稿或 Windows 应用中的文字。流式预览、准确的输入落点和可取消的录音同属主链路，决定功能能否日常使用。

## What Changes

- Windows x64 同频聊天框提供语音按钮和快捷键，支持按住说话、按一下开始再按一下结束，以及取消。用户可以边录边看到转写，最终结果一次写入原选区。
- 增加用户主动启用的 Windows 全局听写，以及托盘、非激活浮层和快捷键设置。全局模式能把文字写到经验证的外部可编辑目标。目标不可确认时，通过浮层显式复制结果。
- 核心链路由 Rust 提供独立的鉴权流式转写入口和供应商适配。Electron 管理登录态、麦克风授权和采集进程的生命周期，Windows 原生代码处理热键与外部编辑目标。
- 交付 Windows 打包预览，覆盖真实 ASR、真机热键、应用间焦点、输入法、停录与取消、故障复验以及独立验收。

会议录制、会议纪要、语音消息转文字、macOS、移动端和个人热词词库属于后续范围。

## Capabilities

### New Capabilities

- `desktop-voice-dictation` 提供可控的 Windows 全局和同频聊天语音输入、流式转写与一次性文字落点。

### Modified Capabilities

当前 OpenSpec 主规格无对应能力条目。

## Impact

- [Electron](../../../syncwave-web/electron)、[聊天工作区](../../../syncwave-web/src/features/chat)和桌面设置加入语音输入，复用 [桌面 UI 合同](../../../docs/engineering/desktop-ui-design-contract.md)。
- [Rust 工作区](../../../syncwave-rust)增加可独立部署的听写入口。它使用真实 Identity 和 Redis，并从服务端配置选定的 ASR 通道。听写没有独立业务库和消息事件。
- 全局模式启用时关闭主窗退到托盘，用户仍可显式退出。权限撤销、录音停止和文字写入有独立验收门槛。
