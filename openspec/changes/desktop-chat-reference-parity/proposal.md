# Proposal

## Why

用户提供了同频 Windows 聊天工作台截图，并补充指定同频 Logo。现有页面已有完整聊天和群资料入口，本变更把新参考图转化为可测量的布局、主题和交互合同，供实现与独立验收共同使用。

## What Changes

- 按[聊天参考图](reference/chat-layout.png)重排浅色 Windows 聊天工作台的标题栏、导航、会话列表、聊天头部、消息、输入区和右侧群信息。
- 认证和应用标识使用用户指定的[透明同频 Logo](reference/syncwave-logo.png)。登录后的侧栏顶部显示当前用户头像，导航通过图标与悬停提示呈现。
- 宽桌面首次进入群聊显示简洁的群信息侧栏。关闭与重新打开走聊天头部同一个入口。右栏按群成员、群公告、群管理呈现，完整功能复用现有管理面板和成员操作。窄视口继续使用 Sheet。
- 冻结 Windows 参考窗口、位置、尺寸、主题取色和可核验的截图差异。将真实数据状态、已有朋友圈入口、新 Logo、对比度修正写入验收预期。

- 用[补充参考图](reference/contacts-moments.png)上半部分对齐联系人和朋友圈，复用真实好友、黑名单、申请、朋友圈和现有发布/互动权限。聊天继续以首张完整窗口截图为基准。

- 根据[朋友圈反馈截图](reference/moments-before.png)改进首页的发布和互动发现性、动态层级与媒体预览。

- 打磨桌面各工作区的布局、字号、操作位置和设置结构，复用当前业务入口与设计基线。

## Capabilities

### New Capabilities

- `desktop-chat-reference-parity`：定义当前同频聊天工作台、群资料侧栏、联系人和朋友圈的视觉和交互合同，以及真实打包验收要求。它以本次视觉为准，接续 [im-group-chat-layout](../im-group-chat-layout/design.md) 的现有群成员、资料及管理行为。

### Modified Capabilities

当前主规格目录没有已发布能力。

## Impact

受影响范围为 `syncwave-web` 中的 DesktopShell、会话列表、聊天区、消息列表、群资料侧栏、相关 shadcn 主题语义 token、品牌资产和桌面验收。共用外壳和聊天区覆盖私聊的回归。朋友圈和设置继续可达，登录和注册界面、认证加载态、Windows 任务栏及包图标复用指定品牌源图。朋友圈详情页和个人页内容采用其各自设计合同。数据库、后端 API、事件、同步、WS、安全边界和业务权限沿用当前有效契约。

依据 [桌面 UI 合同](../../../docs/engineering/desktop-ui-design-contract.md)、[Chat UI 合同](../../../docs/engineering/chat-ui-design-contract.md)、[现有群布局合同](../../../docs/engineering/group-chat-layout-ui-design-contract.md)和[项目验收标准](../../../docs/engineering/acceptance-standard.md)。

