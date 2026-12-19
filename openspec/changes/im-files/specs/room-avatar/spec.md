# Spec Delta

## Purpose

定义群聊真实头像的文件引用、字段迁移、owner/admin 设置与版本守卫、当前成员读取授权、同步传播以及替换/清空/解散时的 Files 引用生命周期。群头像只保存 file_id，不复制文件元数据、不使用公开 URL，并复用 G2 的群资料权限与 `profile_version` 语义。

## ADDED Requirements

### Requirement: 群头像字段与迁移顺序
Collaboration SHALL 以独立迁移 `0006_room_avatar.sql` 在 G2 的 `0004` 与置顶的 `0005` 之后为 `rooms` 追加唯一字段 `avatar_file_id bigint NULL`；不新增表、不预建文件元数据/URL 字段、不增加外键、UUID 或触发器，现有房间均为 NULL，direct 房间 SHALL 永远为 NULL。该字段 SHALL 使用 Files 生成的 BIGINT 雪花 ID（API 中为十进制字符串），Collaboration 只保存 file_id；房间摘要/详情/同步中的展示元数据必须另行经 Files 读取。群资料版本复用 `profile_version`，本能力允许 avatar_file_id 的实际变化参与递增；迁移不得修改 `0001`–`0005` 或引入收藏引用表。

#### Scenario: 迁移与直接房间约束
- **WHEN** 在已有 G2 与 pin 数据库上依次执行 `0005` 和 `0006` 迁移并查询 schema
- **THEN** 新列 `avatar_file_id` 为空、无外键/新表/索引/触发器，direct 房间全部为空；数据库约束禁止 direct 房间保存非空头像

#### Scenario: 旧房间与群资料字段
- **WHEN** 客户端读取迁移前存在的群或 direct 房间摘要/详情
- **THEN** 群头像为 NULL，不出现伪造 URL、默认图片或未迁移的文件元数据；direct 房间不提供群头像编辑

#### Scenario: 迁移前置缺失时阻断
- **WHEN** 计划应用 `0006_room_avatar.sql` 但 G2 `0004` 或 pin `0005` 尚未应用/验证
- **THEN** 本变更 Apply/验收保持 blocked，不跳过迁移顺序、不把 G2/pin 内容复制进本迁移，不通过修改旧迁移求通过

### Requirement: 群头像设置、替换与清空
群头像写入 SHALL 只通过现有群资料 `PATCH /v1/rooms/{id}` 的扩展字段完成：group owner/admin 在 active 群中提交 `expected_profile_version` 及可选 `name`、`announcement`、`avatar_file_id`（字符串或显式 NULL），至少一个资料字段；owner/admin 权限、direct 房间限制、active 状态及版本比较由服务端事务内复验，无全局管理员绕过。设置或替换非空头像时，操作者 SHALL 使用自己经 Files 上传的、ready 且 purpose=`room_avatar` 的安全位图文件；Collaboration SHALL 在本地事务外以新的 profile 版本调用 Files reserve（ref_type=`room_avatar`、ref_id/scope_id=room_id），事务内锁房间并复验后，才在同一事务更新 `rooms.avatar_file_id`、递增一次 `profile_version` 并写入相应 `file.reference.confirmed`/`file.reference.released` Outbox。实际值未变化的资料请求 SHALL 不递增 `profile_version`、不调用 Files reserve、不写文件引用事件；请求变更了任意一个群资料字段时版本只递增一次。版本冲突、权限变化、文件失效/非 owner/非安全位图、Files 不可用或本地事务失败 SHALL 保持原头像与原版本，不出现半提交；已做但未确认的预留由 Files 对账。清空头像 SHALL 在事务内将字段置 NULL、递增版本并写旧 room_avatar 引用的 release 事件，不需要为文件读取申请 grant，也不因 Files 暂时不可用而丢失已有引用的释放事件。直接房间、disbanded 房间或非 owner/admin SHALL 被拒绝。

#### Scenario: owner/admin 设置或替换群头像
- **WHEN** active 群的 owner/admin 以未过期的 `expected_profile_version` 提交自己上传的安全 `room_avatar` 文件
- **THEN** Files reserve 成功后事务锁房间、复验角色/版本并更新 avatar_file_id、只递增一次 profile_version，同事务写新引用的 confirmed（如有旧头像则写其 released）；返回的 RoomDetail 含新 file_id 与版本

#### Scenario: 普通成员或旧版本被拒绝
- **WHEN** 普通成员尝试写入头像，或 owner/admin 用过期 `expected_profile_version` 提交新头像/群名
- **THEN** 返回真实 403/409 稳定错误，avatar_file_id 与版本不变，不写文件引用事件；不自动用旧版本重试

#### Scenario: 非 owner 上传者、错误用途或非安全位图
- **WHEN** owner/admin 尝试绑定其他用户上传的文件、purpose 不是 room_avatar 的文件、或不是安全位图的文件
- **THEN** 服务端以稳定不可用错误拒绝且房间不变；不把消息 content_type 或客户端声明当成文件安全证明

#### Scenario: 无变化请求
- **WHEN** owner/admin 提交的 name/announcement/avatar_file_id 与当前值全部相同
- **THEN** 不递增 profile_version、不写 Files 事件、不新增历史/系统消息；返回真实当前状态

#### Scenario: 清空群头像
- **WHEN** owner/admin 提交 `avatar_file_id: null` 且当前头像非空
- **THEN** 字段置 NULL、profile_version 递增、写旧 room_avatar 引用的 released 事件；无需新文件、不返回旧文件公开 URL

#### Scenario: Files 不可用时写入失败
- **WHEN** 设置或替换头像时 Files 不可用或 reserve 失败
- **THEN** 房间头像与版本保持原值，无消息/事件假成功；清空已有头像仍可完成本地变更并排队释放，不伪造 Files 成功响应

#### Scenario: 并发资料更新
- **WHEN** 并发的群名/公告与群头像修改以同一 expected_profile_version 提交
- **THEN** 房间锁与版本条件最多允许一个成功；另一个收到 profile_version_conflict，不回退/覆盖已成功的头像，失败请求的未确认 Files 预留由对账清理

### Requirement: 群头像读取授权
Collaboration SHALL 在文件读授权端点支持 `context.kind=room_avatar`（携带 room_id）；当前 active 成员在当前 active 群且 `rooms.avatar_file_id` 恰好等于请求 file_id 时 SHALL 获得 purpose=`room_avatar` 的 30s file grant。非成员、已退出/被移除、disbanded 群、头像为空、旧头像（已被替换/清空）SHALL 被即时拒绝签发；没有群头像的公开 URL 或预签名 URL。授权与版本/可见性以当前持久事实为准，不通过消息好友门禁或 Files 回查；Files 本地验证 grant、用途与 Identity 当前会话，超出 30s TTL 失效，已开始的字节流不保证中断。群头像上传 owner 在文件绑定前允许未绑定预览；绑定后即使是上传 owner 或当前管理员也 SHALL 必须具备有效 grant。

#### Scenario: 当前成员读取当前头像
- **WHEN** 当前 active 成员请求当前群头像 file_id 的 room_avatar grant
- **THEN** 获得短期 grant，Files 按 purpose=room_avatar 验证后可读取元数据/内容；响应不返回公共图片 URL 或对象路径

#### Scenario: 非成员或旧头像拒绝
- **WHEN** 非成员/被移除成员、群解散后用户，或群头像替换后的旧 file_id 被请求
- **THEN** grant 端点即时省略/拒绝，旧 grant 最多在剩余 30s TTL 内可用，新请求不能继续读取旧头像

#### Scenario: 上传 owner 绑定后不保留豁免
- **WHEN** 群头像文件完成 confirmed 绑定后，上传 owner 没有 grant 直接请求读取
- **THEN** Files 按已绑定文件规则拒绝，不存在上传 owner/管理员的永久直读通道

#### Scenario: 无头像与直接房间
- **WHEN** 群尚未设置头像，或尝试为 direct 房间申请 room_avatar grant
- **THEN** 不签发任何头像 grant，不访问 Files，不返回占位 URL 或假图片

### Requirement: 资料与同步传播
`RoomSummary`、`RoomDetail` 与 `/v1/sync` 的房间摘要 SHALL 返回 `avatar_file_id`（可为 NULL）及既有 `profile_version`，但 SHALL NOT 返回文件名、MIME、大小、缩略图或 URL；direct 房间字段为 NULL。群头像变更 SHALL NOT 写新的用户控制事件、消息/room_events 或群资料 WS 帧，不推进消息队列或 `last_activity_at`；其他设备/会话通过下一轮 `/v1/sync`、房间详情响应或重新进入群聊按 `profile_version` 收敛，客户端必须忽略旧版本摘要的迟到覆盖。客户端在拿到新 file_id 后按每次操作获取 Files grant；撤回/解散/无权限时的头像读取按当前事实拒绝。头像读取不得引入 N+1 或把文件元数据写回消息/群资料缓存的事实字段。

#### Scenario: 另一设备同步看到新头像
- **WHEN** 一台设备完成群头像替换，另一设备下一轮同步或拉取群详情
- **THEN** 看到新的 avatar_file_id 与递增的 profile_version，随后经 Files grant 获取元数据/图片；没有新的 WS 业务帧或群资料系统消息

#### Scenario: 迟到旧版本摘要不覆盖
- **WHEN** 旧 profile_version 的房间摘要晚于新摘要到达客户端缓存
- **THEN** 客户端按版本/真实同步合并保留较新头像，不用旧 file_id 请求新授权或显示假成功

#### Scenario: 房间解散后的资料
- **WHEN** 群解散并同步到其他会话
- **THEN** 群状态为 disbanded/按 G2 控制移除；所有新的头像读取授权立即拒绝，Files 引用由 room scope release 清理，资料不返回公开 URL

### Requirement: 群头像引用与生命周期
群头像绑定 SHALL 在 Files 建立 `ref_type=room_avatar`、`ref_id=room_id`、`scope_id=room_id`、`ref_version` 等于对应 `profile_version` 的引用；替换/清空 SHALL 以更高的新版本释放旧引用，确认/释放事件只经独立 Files 引用 Outbox/stream 处理。群解散 SHALL 用房间 scope 释放批量释放该房间所有 message 与 room_avatar 引用，保留收藏引用且不逐消息枚举；成员退出/移除、好友删除/拉黑 SHALL NOT 释放房间头像或消息引用。Files 引用只保护对象、GC 与版本，不作为群头像读取授权；头像替换后旧文件如无其它引用则在 Files 宽限后按失败安全 GC 回收。删除/清空头像不得删除文件对象本身或绕过 Files 生命周期。

#### Scenario: 替换头像释放旧引用
- **WHEN** 群头像从 file_a 替换为 owner/admin 新上传的 file_b
- **THEN** 同一房间事务写 file_b 的 confirmed 与 file_a 的 released（新 profile_version）；Files 消费后删除旧 room_avatar 引用，file_a 在无其它引用且过宽限后被 GC，file_b 受引用保护

#### Scenario: 清空后旧文件不自动删除
- **WHEN** 群头像被清空
- **THEN** Collaboration 只释放 room_avatar 引用；Files 按引用与宽限决定是否回收对象，不在 Collaboration 事务中直接删对象或绕过 Files

#### Scenario: 解散释放 message 与头像
- **WHEN** owner 解散群聊
- **THEN** 房间 scope release 使该房间 message 与 room_avatar 引用批量释放；收藏引用若存在不被 room scope 命中；新头像读取 grant 被拒，成员控制事件/房间状态沿用 G2

#### Scenario: 成员移除不释放引用
- **WHEN** 群成员被移除或群主转让导致角色变化
- **THEN** Files 不因移除/角色变化收到释放事件；头像所有权与读取资格只按当前 active 成员及 room_avatar grant 判断
