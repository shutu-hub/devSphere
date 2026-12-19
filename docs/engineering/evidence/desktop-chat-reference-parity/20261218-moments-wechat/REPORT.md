# 朋友圈首屏与时间流验收

2026-12-18。依据用户提供的三张微信截图和 [当前视觉设计](../../../../../openspec/changes/desktop-chat-reference-parity/design.md)。候选包身份见 [SHA-256](package-sha256.txt)。

- 最终 Windows 打包与 OpenSpec strict、TypeScript、lint、118 项前端单元/合同测试通过。
- 最终真实 Electron 套件 7/7，覆盖相机发布、本人封面上传和首页显示、全文展开收起、单图宽高比、多图网格、查看媒体、真实点赞与评论、评论聚焦与回复删除、分页刷新、失败恢复及无障碍四档宽度。[E2E 日志](validated-e2e.log)
- 在有真实评论预览的既有验收账号上复查外层 viewport 与文档高度均为 800，时间流内容高度为 1663。组合 E2E 同时断言文档没有外层滚动。[滚动复查](scroll-check.log)
- 截图内容为隔离账号通过真实服务产生的验收资料。[首页封面与动态](moments-cover-and-feed.png) · [滚动后的表头与单图](moments-scrolled-feed.png)

独立结论为 **passed**，限本轮朋友圈首页。未参与实现的验收者在相同 app.asar 上复跑主真实业务场景 1/1，检查封面首屏、滚动表头、时间流唯一滚动条和已保存媒体。[独立复测日志](independent-e2e.log)
