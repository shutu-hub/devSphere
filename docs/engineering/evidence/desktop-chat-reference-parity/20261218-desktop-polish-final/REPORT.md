# 同频桌面整体排版与头像导航验收

2026-12-18。Windows 打包候选以 [包校验值](package-sha256.txt) 标识。依据 [整体界面细节合同](../../../../../openspec/changes/desktop-chat-reference-parity/design.md)。

## 已验证

- 登录、窗口导航、聊天与群资料、联系人、朋友圈和设置完成本轮排版。认证后导航左上角为账号头像。四个导航入口均通过图标访问，按钮带对应的 Windows 悬停文字。
- 1534×975 聊天主标题底线 y=145、右栏起点 x=1145 均进入允许误差。960 宽度的群资料 Sheet 关闭后焦点回到入口。1440 通讯录并排显示列表及资料，390 资料可返回列表。设置按可用宽度折行，390 宽度的关闭与页脚按钮可达。
- 类型检查、lint、118 项前端测试通过。最终打包测试 8/8，其中工作区和朋友圈对应真实服务，Electron 安全合同测试使用其专用 IPC fixture。[最终测试](validated-e2e.log)
- 未参与实现的独立验收者在同一 app.asar 上复跑工作区用例，通过 1/1。独立结论 **passed**，范围为桌面排版与头像导航。[独立复跑](independent-e2e.log)

## 展示证据

[登录](login.png) · [头像导航与群信息](chat-and-group.png) · [宽屏联系人](contacts-wide.png) · [窄屏联系人](contact-profile-390.png) · [窄屏群资料](group-sheet-960.png) · [朋友圈](moments.png) · [个人朋友圈](moments-profile.png) · [设置](settings.png) · [窄屏设置](settings-390.png)

## 其余验收状态

完整的正常聊天参考图验收仍 **blocked**。最终候选的真实聊天用例在等待已送出的历史消息时超时。独立服务验证中，发送返回消息 ID 后，历史窗口仍返回空集合。[完整聊天日志](chat-reference.log) · [独立历史诊断](independent-history.log)
