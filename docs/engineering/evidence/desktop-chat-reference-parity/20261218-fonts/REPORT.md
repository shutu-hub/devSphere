# Windows 字体对照验收

2026-12-19。参考 Family Office 主站入口、MiSans 本地字体声明和已安装共享主题的 sans/mono token。同步 Outfit Variable 的拉丁及扩展拉丁、MiSans 四个字重、IBM Plex Mono 拉丁四个字重。十个字体源文件的 SHA-256 均与参考应用文件一致，应用包包含字体告知。

- 打包 Electron 的实际登录标题为 MiSans，设置账号名为 Outfit Variable，服务地址输入框为 IBM Plex Mono。[实际字形](rendered-fonts.log) · [效果](font-families.png)
- 独立结论 **passed**。同一 Windows 包通过真实字形检查，MiSans、IBM Plex Mono 的 400/500/600/700 分别加载对应字形，禁用缓存并拦截渲染器 HTTP(S) 后十个本地字体仍成功加载。[独立字重和本地加载](independent-fonts.log) · [独立真实页面](independent-rendered-fonts.log)
- OpenSpec strict、TypeScript、lint、118 项单元/合同测试和真实打包工作区验证 1/1 通过。[布局回归](workspaces.log) · [包身份](package-sha256.txt)
