# Windows 与认证品牌验收

2026-12-18。仅限本次 Logo 更新。独立验收结论为 **passed**。

- 使用用户指定的同频波形为共同图形源，并从裁切图生成透明 PNG 和 16/24/32/48/64/128/256px ICO。TypeScript、lint、118 项测试和 [Electron 桌面边界 2 项测试](electron-e2e.log) 均通过。
- 实际打包 Electron 的登录、注册画面均成功加载标题栏和品牌区波形、双语字标。[登录](login.png) · [注册](register.png) · [独立认证检查](independent-auth.log)
- 独立使用 Windows PrivateExtractIcons 读取普通包和便携包的 16/32/48/256px 图标，用 WM_GETICON 读取真实运行中窗口的大小图标，与源 ICO 逐像素一致。[原生检查](independent-native.log) · [像素对比](independent-icon-diff.log) · [包校验值](package-sha256.txt)
- 已固定的 Windows 快捷方式缓存由系统维护，本次验收未改动现有固定项。前一轮聊天验收见 [原报告](../20261218-apply/REPORT.md)。
