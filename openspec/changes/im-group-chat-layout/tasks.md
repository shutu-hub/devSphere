# Tasks

- [ ] 1.1 分析参考图并冻结本变更 UI 合同/受影响 Surface（群聊头部、消息/composer、常驻群信息侧栏、成员搜索/网格/添加/移出、群资料/管理、窄屏回退）；更新 `docs/engineering/group-chat-layout-ui-design-contract.md` 与 `contacts-groups-ui-design-contract.md`，明确参考图范围外字段不实现、不伪造；验证无后端/API/迁移变化。
- [ ] 1.2 实现宽桌面群聊布局与常驻右侧群信息侧栏（≥1280px），保留现有消息待发/已读/撤回/文件/表情/同步/只读状态；群头部显示真实群名与成员数；960–1279px 可收起侧栏或 Sheet、390px 全屏 Sheet；复用真实群/成员/资料/头像数据，不新增第二 Query/store/假数据。
- [ ] 1.3 实现参考层级成员区与群资料区：真实成员搜索、头像网格、添加/移出、群名/公告、群头像与现有角色/禁言/转让/退出/解散入口；保留权限矩阵、成员分页/`acl_version`、资料版本冲突、确认/焦点归还、错误/重试；500 成员加载/搜索状态真实。
- [ ] 1.4 验证与无障碍：typecheck/lint/unit/build 与真实打包 Electron（普通 ACL 临时路径、保持 sandbox）截图/功能 E2E，覆盖真实双/三账号、390/960/1280/1440、键盘/Tab/Escape/焦点归还/IME/reduced-motion/对比度/44px/无横向溢出；不出现参考图范围外假入口、假成员、假资料、假计数。
- [ ] 1.5 回归并留存证据：确认 G2 群管理/单聊、Files 文件/群头像、Stickers 表情/收藏、sync v4/WS v3 及既有聊天/待发/重连/E2E 语义未受布局影响；后端/协议/迁移未修改。证据写入 `docs/engineering/evidence/wechat-im-parity/group-chat-layout/<attempt>/`，最终独立 Agent 复核后再交付；不提交/推送/归档/部署。
