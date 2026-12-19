# 同频桌面参考图实施与验收

2026-12-18，Windows 11，Electron 45.7.0，pnpm 10.10.0。宿主 Node 为 24.21.0，运行命令提示 package.json 期望 24.24.0。代码为 refactor 上未提交的工作区，基点 `ea69b4ca33b511c0aa18c829a06063b0d0d14c7a`。候选包以 [app.asar 和可执行文件 SHA-256](package-sha256.txt) 标识。

## 已验证

- OpenSpec 严格校验、TypeScript、lint 和前端单元/合同测试 118/118。Windows 目录包构建成功。[测试日志](unit.log) · [打包日志](pack-final.log)
- 最终真实打包 Electron 桌面边界用例 2/2。该套件自带窄 IPC fixture，用途是桌面安全合同。[桌面测试](electron-e2e.log)
- 最终包的朋友圈真实服务 E2E 1/1。验证朋友动态、发布、点赞、评论、图片、封面、删除及已绑定的作者头像。[测试日志](moments-e2e.log) · [朋友圈截图](moments-reference.png)
- 真实 Identity 注册并回读小岚、阿泽、苏苏的对应头像引用。最终 Electron 截取联系人和群成员真实图像，验收用例通过了联系人搜索匹配与无结果断言，再进入群聊。三个账号及查看用账号见 [验收账号](reference-users.json)。[联系人](contacts-reference.png) · [群成员](group-avatar-reference.png)
- 比较器使用离线控制图证明正确颜色返回 0，变色平面返回 1。[离线自测](color-selfcheck.log)

## 阻塞

整体独立验收结论为 **blocked**。主 Realtime 17003 在复测时健康，第二网关 17004 仍拒绝连接。最终包可登录、同步出会话与好友并加载群资料，但 WS 显示版本不兼容。真实写入接口接受请求后，历史 API 返回空列表。组合用例在等待最后一条真实消息时停止。带消息的正常态几何、分区色差、完整无障碍、窄屏及双网关回归均缺通过证据。工作未切换 live 环境。

[独立结论](INDEPENDENT-ACCEPTANCE.md) · [首次复跑](reference-e2e-retry.log) · [最终头像包复跑](reference-e2e-avatars.log) · [初次依赖检查](health.log)
