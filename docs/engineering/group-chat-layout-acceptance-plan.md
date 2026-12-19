# 群聊消息与群基本信息布局验收计划（im-group-chat-layout）

日期：2026-12-17；依据：[设计](../../openspec/changes/im-group-chat-layout/design.md)、[布局 UI 合同](group-chat-layout-ui-design-contract.md)、[程序最终验收计划](wechat-im-parity-acceptance-plan.md)、[G2 验收](g2-contacts-groups-acceptance-plan.md)。本变更只验 Web/Electron 群聊布局与参考图映射，不验后端新能力。

## 1. 范围与前置

- 前置：G2/Im-files/Im-stickers 的真实群、成员、角色、头像、文件/表情、sync v4、WS v3 已实现；真实 PostgreSQL/Redis/NATS/MinIO/Identity/Collaboration/Files/Realtime 与真实打包 Electron 可用。
- 参考：`docs/engineering/reference/wechat-group-chat-layout-reference.png`。只借鉴布局信息架构，不复制其品牌/真实用户头像/旧视觉；不实现范围外群二维码/查找聊天内容/入群审批/群备注/群昵称/语音视频等，不出现假入口。
- 本变更无后端改动；最终独立 Agent 在最终 revision 复核，结论 passed/failed/blocked，失败/阻塞不被其他通过项抵消。

## 2. 验收矩阵

| 场景 | 必须证据 |
| --- | --- |
| 宽桌面布局 | 1280×800/1440×900 真实 Electron：群聊主区与常驻群信息侧栏并排；真实群名/成员数/群头像/成员搜索/网格/添加/移出/资料/管理可见；侧栏独立滚动、无横向溢出 |
| 消息与 composer | 现有文本/图片/文件/表情消息、发送者头像/名称、待发/ACK/失败、已读/撤回、历史加载、只读/禁言可正常操作；新布局不改变 sync v4/WS v3/pending 语义 |
| 成员搜索/网格/管理 | 真实群成员搜索、加载/分页/版本冲突/权限；owner/admin 添加/移出/角色/禁言/转让/退出/解散与真实服务端一致；500 成员真实加载/搜索不伪造完整列表 |
| 窄屏回退 | 960×640 使用可收起面板或 Sheet；390px 全屏 Sheet；群聊/composer 可用，无横向溢出，关闭焦点归还 |
| 范围外不伪造 | 参考图 QR/聊天搜索/入群审批/群备注/群昵称/语音视频/麦克风等不出现可点击假入口或假数据；页面不泄露真实用户/旧系统品牌素材 |
| 无障碍/安全 | 键盘/焦点/Escape/IME/44px/对比度/ reduced-motion；Main token/IPC/CSP/sandbox/导航/权限不退化；真实文件/表情/头像授权不经新布局绕过 |
| 回归与证据 | 真实双/三账号截图；G2/Files/Stickers/既有聊天 E2E 回归；后端/迁移/API/协议无修改；证据绑定最终 revision/环境/命令/退出码/日志 |

## 3. 退出条件

- [ ] UI 合同与 OpenSpec 变更 validate；设计已冻结，无未决范围外能力。
- [ ] 上述矩阵真实通过；没有假入口/假数据；既有真实功能和后端契约不变。
- [ ] 最终独立 Agent 对最终 revision 出具唯一结论；不提交/推送/归档/部署，遗留/阻塞如实记录。
