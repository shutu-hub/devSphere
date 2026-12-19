# Spec Delta

## Purpose

定义独立的 Files 服务：拥有文件元数据、对象字节与缩略图、上传/下载代理、短时读授权验证、`file_references` 预留与生命周期、失败安全的对象 GC 及真实私有 MinIO 接入。本能力不拥有房间、消息或收藏资格事实，不替代业务 owner 的授权；服务必须可运行在真实 PostgreSQL 与 MinIO 上。

## ADDED Requirements

### Requirement: 独立文件事实、最小模型与真实对象存储
Files SHALL 作为独立服务拥有 `files` 与 `file_references` 数据、对象字节/缩略图、上传/下载代理和引用清理；文件元数据与对象内容 SHALL NOT 存储在 Collaboration/Identity 数据库或消息、同步、WS 帧中。所有持久业务 ID SHALL 为 BIGINT Sonyflake（JSON 中为十进制字符串），`files` 与 `file_references` 之间及跨服务引用 SHALL NOT 使用外键；引用表 SHALL 使用规范化复合键而不是新增无独立生命周期的行 ID。Files SHALL 只把对象字节保存在私有 MinIO bucket 中，不向客户端暴露 bucket、对象 key、endpoint 或可直接访问的对象 URL。

#### Scenario: 文件元数据只由 Files 返回
- **WHEN** 客户端读取一条图片、文件或表情消息
- **THEN** 消息只包含规范 JSON 中的 `file_id`，文件名、大小、内容类型、宽高、缩略图与 URL 只能通过 Files 的元数据/读取接口获得

#### Scenario: 私有对象存储不公开
- **WHEN** 未持有 Files 凭据的客户端尝试直接访问对象存储或从 Files 响应中寻找对象 key/URL
- **THEN** 无法通过 MinIO 匿名读取对象，Files 响应和消息数据不包含 bucket、key、endpoint 或预签名 URL

#### Scenario: 数据库与角色隔离
- **WHEN** 验收使用 Files runtime、Files migrator、Other runtime 角色分别访问 `syncwave_files`、其它业务库和 DDL
- **THEN** Files runtime 只能 DML 自身两表、不能执行 DDL 或连接其它业务库，Files migrator 只能执行自身数据库迁移，其他业务 runtime 不能访问 Files 数据库

### Requirement: 单请求代理上传与就绪语义
Files SHALL 只通过服务端代理的单请求流式上传接收文件：用户经 Identity 会话认证后以原始字节 body 上传，必须提供合法 `Content-Length`、声明 `purpose`（`message`、`sticker` 或 `room_avatar`）并可选提供经净化的展示文件名；服务端 SHALL NOT 使用客户端 MIME/扩展名作为内容类型，不提供预签名直传、分片续传或内容去重。上传 SHALL 先写入不可对外服务的 staging 对象，完成长度/内容/图像校验后再最终化为 ready；只有 ready 已提交后才返回 `201` 与 `FileView`。任何失败、取消、超时或崩溃 SHALL NOT 产生可读取的 ready 文件；重试 SHALL 得到新文件 ID，不自动重放已发送字节。

#### Scenario: 合法图片上传成功
- **WHEN** 已认证用户以 `purpose=message`、正确 `Content-Length` 上传一个合法且未超过限制的 PNG 文件
- **THEN** Files 在对象存储中写入私有对象并完成缩略图/校验，成功后返回 `201` 与只含 `id/name/content_type/size/width/height/has_thumbnail` 的 `FileView`，未绑定阶段仅上传 owner 可预览

#### Scenario: 缺少长度或超限
- **WHEN** 上传缺少 `Content-Length`、请求头长度与实际字节不一致，或超过对应 purpose 的大小上限
- **THEN** Files 在上传流读取/处理过程中拒绝该请求，不创建可读取的 ready 文件，也不把部分对象暴露给下载接口

#### Scenario: 上传取消或对象存储失败
- **WHEN** 上传客户端断开、上传处理在 staging 后失败，或 MinIO 在写入/最终化期间不可用
- **THEN** 上传不返回成功，文件保持不可读取；残留的上传行/staging 对象由清理流程回收，不能留下 ready 而无完整对象

#### Scenario: 上传重试不隐藏新文件身份
- **WHEN** 上传因网络或服务失败后用户再次上传同一内容
- **THEN** 第二次上传获得新的文件 ID，旧尝试不被自动续传或作为同一文件复用

#### Scenario: 显示文件名过滤
- **WHEN** 客户端提交含路径分隔符、控制字符或超长字节的展示文件名
- **THEN** Files 使用净化后的安全展示名或合法拒绝，且展示名从不参与对象 key 或本地文件路径

### Requirement: 内容嗅探、安全位图与格式/限额限制
Files SHALL 以服务端字节嗅探和完整解码确定内容类型；PNG、JPEG、GIF、WebP SHALL 只有在实际完整解码、尺寸/像素/帧数限制均满足时才可作为安全位图使用。安全位图上传 SHALL 尝试生成受控的重编码 PNG 缩略图：成功时 `has_thumbnail=true`，有界生成失败时 SHALL 允许原图按安全位图 ready、`has_thumbnail=false` 并记录指标，不能返回假缩略图或让原图变成不可读；不得由上传者声明替代尝试。SVG、HTML、XHTML、XML、JavaScript、CSS 等活动 Web 内容 SHALL 被拒绝上传；图片/表情消息以及群头像使用的文件 SHALL 是已验证安全位图，`content_type` 等消息字段 SHALL NOT 作为文件安全性的依据。默认上限（实现前由 lead 最终确认；未确认前测试按此断言）为：通用 `message` 文件 25 MiB、`sticker` 5 MiB、`room_avatar` 5 MiB；安全位图单边 ≤8192 px、总像素 ≤16777216、动画帧数 ≤120、累计解码像素 ≤67108864；空文件 SHALL 被拒绝；缩略图使用重编码 PNG、长边 ≤320 px。非安全位图附件 SHALL 只以不可执行附件形式返回。

#### Scenario: 活动内容被拒绝
- **WHEN** 用户上传 HTML、SVG 或 XML 内容，即使声明为图片或扩展名为 `.png`
- **THEN** Files 拒绝上传，不保存可 inline 的 ready 图片，不生成缩略图

#### Scenario: 伪装或损坏图片被拒绝
- **WHEN** 上传的字节声称是 PNG/JPEG/GIF/WebP 但无法完整解码、被截断或宽高/像素/帧数超过上限
- **THEN** Files 返回稳定图像错误并拒绝该文件，不能以 ready 图片或缩略图暴露

#### Scenario: 安全图片得到缩略图
- **WHEN** 合法的 PNG/JPEG/GIF/WebP 在限制内上传成功
- **THEN** Files 保存原字节与一个重编码的 PNG 缩略图，`FileView` 报告正确的宽高与 `has_thumbnail=true`，原始字节可完整回读

#### Scenario: 缩略图失败不伪造成功
- **WHEN** 安全位图通过完整解码和原图存储，但有界缩略图生成失败
- **THEN** 文件只能以真实 `has_thumbnail=false` 的原图 ready，原图仍可安全读取；不存在假缩略图或把失败当成功缩略图

#### Scenario: 普通文件与安全位图区分
- **WHEN** 用户上传一个合法但不属于安全位图的通用文件作为 `file` 附件
- **THEN** Files 可按 `application/octet-stream`/不安全附件保存并仅以 attachment 方式返回，不能自动 inline、预览或宣称为图片

### Requirement: 读取 API、短时读 grant 与未绑定 owner 预览
Files SHALL 提供单文件/批量元数据、原文件字节与缩略图读取，并在每个请求验证当前 Identity 会话。已绑定文件（`bound_at` 非空）的所有读取（包括上传者本人）SHALL 需要有效 file grant；只有尚未绑定的文件允许其上传 owner 无 grant 预览。Files SHALL 本地验证 Collaboration 用独立密钥签发的 HMAC grant，绑定用户、会话、文件、用途（`message`、`room_avatar` 或为未来收藏预留的 `sticker_favorite`）与过期时间；grant TTL SHALL 不超过 30s，不接受过期 grant，不在读取时回调 Collaboration，不以文件 ID 不可猜作为授权。grant 不得出现在 URL、消息、日志或 renderer 中：内容/缩略图/单文件读取只放在 `X-Syncwave-File-Grant` 请求头；批量元数据 JSON 接口只把每项 grant 放在受控请求体（不涉及字节，且同样不出 URL/日志）。未授权、缺失、已删除或正在删除的文件读取 SHALL 不能被区分（统一不可用，外部 code 为 `file_not_found`），且不得触发 MinIO 读取；单文件内容/缩略图读取中已过期但签名/绑定有效的 grant 返回 `401 file_grant_expired`，批量元数据中不允许/过期的项 SHALL 省略。读取响应 SHALL 使用服务端确定的类型、`Content-Disposition`、`X-Content-Type-Options: nosniff`、沙箱 CSP、`Referrer-Policy: no-referrer` 与 `Cache-Control: private, no-store`；仅安全位图可 inline，其余为 attachment；支持单段 Range、强 ETag、条件请求与缩略图。Files SHALL NOT 重定向到对象存储。

#### Scenario: owner 未绑定可预览，绑定后需要 grant
- **WHEN** 上传 owner 在文件尚未绑定任何业务引用时请求元数据/缩略图/字节
- **THEN** 请求成功；当文件被消息/群头像等引用确认绑定后，同一 owner 无有效 grant 的读取被拒绝（`file_not_found`），不能继续使用永久上传者豁免

#### Scenario: 其他用户伪造或猜测 file_id
- **WHEN** 另一已认证用户直接使用猜测到的 file_id 请求元数据/内容，且没有有效 grant
- **THEN** Files 拒绝并返回与不存在文件相同的错误，不泄露文件存在性，不读取 MinIO

#### Scenario: 有效 grant 读取
- **WHEN** Collaboration 为当前用户/会话签发文件在当前消息或群头像上下文的 30s 内 grant，Files 验证签名、claim 与 Identity 当前会话后收到读取请求
- **THEN** 元数据/缩略图/内容读取成功；无缓存、无 Collaboration 回调；会话撤销后 Identity 验证立即拒绝

#### Scenario: grant 过期和重放
- **WHEN** 客户端在 grant 过期后重放旧 grant，或把 grant 用于另一个 file_id/用户/会话
- **THEN** 过期 grant 返回 `401 file_grant_expired`，错误绑定返回统一不可用；Files 不因 grant 有效但绑定不匹配而读取对象

#### Scenario: 条件与范围读取
- **WHEN** 已授权客户端带合法 `Range` 或 `If-None-Match` 读取字节
- **THEN** Files 返回正确的 `206`/`304`/`416` 语义与 `ETag`/`Content-Range`/`Accept-Ranges`，不返回对象存储重定向或 key

### Requirement: 内部预留、引用版本与保护
Files SHALL 仅接受经认证的 Collaboration 服务内部调用创建引用预留；当前变更的调用方 SHALL 为发送文件类消息、修改群头像及后续收藏流程传入受信的 `ref_type/ref_id/scope_id/ref_version/actor_user_id/use/use_basis`。Files SHALL 校验自身可证明的事实（文件 ready、purpose、owner、use 与安全位图类别、服务调用方），不得信任客户端直接给出的 actor/授权；不得用 `file_references` 行替代业务授权。预留 SHALL 在业务事务提交前即保护文件不被 GC；同一引用身份的相同版本重试 SHALL 幂等，更高版本 SHALL 更新预留，更低版本 SHALL 被拒绝且整个请求不产生部分预留。内部 reserve 只接受服务凭据，不提供内部 confirm/release HTTP 接口。

#### Scenario: 文件消息预留成功
- **WHEN** Collaboration 以 Files 服务凭据、预生成的 message_id、房间 scope 和发送者 owner 断言为 `image`/`file`/`sticker` 预留一个 ready 文件
- **THEN** Files 校验通过后持久化未确认预留，即使消息事务尚未提交该文件也受保护；返回稳定成功

#### Scenario: 未授权或类型不符的预留
- **WHEN** 非 Collaboration 服务凭据调用 reserve，或声明的 actor 不是上传 owner（当前无活跃收藏断言），或文件未 ready/用途不符/声明的 image/sticker 不是安全位图
- **THEN** Files 拒绝请求，不创建部分预留，不授予读取权限

#### Scenario: 预留幂等与版本守卫
- **WHEN** 同一引用身份/版本重复调用 reserve，或更高版本重新预留，或较低版本迟到
- **THEN** 相同版本幂等成功且不重复副作用；更高版本将引用更新为新的未确认预留；较低版本返回冲突且不覆盖当前引用

#### Scenario: 无 confirm/release 后门
- **WHEN** 调用方尝试用 HTTP 直接确认/释放引用而未经验证的 Outbox 事件
- **THEN** Files 不存在此类内部 HTTP 接口，不能用 HTTP 旁路绕过事件路径

### Requirement: 引用事件消费、释放与房间范围清理
Files SHALL 只消费专用 Files 引用事件流中的 `file.reference.confirmed`、`file.reference.released` 与 `file.scope.released` 事件；事件 envelope `schema_version` 必须为 2，且必须验证事件类型/字段，不消费 `events.collaboration.>`，也不解析消息正文。确认只更新已存在且版本匹配的预留，不创建新引用；释放仅删除版本严格更新的引用。Files SHALL 保证重复、乱序、迟到事件幂等/安全；未知或格式错误事件先持久发布到 Files DLQ 再 ACK，DLQ 发布失败不得 ACK。群解散的房间 scope 释放 SHALL 批量释放该房间所有 message 与 room_avatar 引用，不逐消息枚举、不释放 `sticker_favorite` 引用；成员退出/移除/好友删除 SHALL NOT 触发 Files 引用释放。事件消费在 DB 提交成功后才 ACK；不建立无真实职责的 Inbox 表。

#### Scenario: 确认事件幂等
- **WHEN** Files 收到同一确认事件一次或多次，且预留存在、版本匹配
- **THEN** 第一次设置 `confirmed_at`/`bound_at`，重复投递保持幂等；缺少预留或版本不匹配的确认不创建引用并记录受控失败

#### Scenario: 乱序与陈旧释放
- **WHEN** 释放/确认事件乱序、重复或携带旧版本到达
- **THEN** Files 不删除较新版本引用、不把已释放引用复活，最终状态与最新版本一致

#### Scenario: 群解散范围释放
- **WHEN** 群解散事务生成房间 scope 释放事件，Files 消费该事件
- **THEN** Files 批量释放该 room 的 message 与 room_avatar 引用，保留用户级 `sticker_favorite` 引用，并在引用移除后为无引用文件启动宽限清理

#### Scenario: 非 Files 事件不被解析为文件引用
- **WHEN** Files 消费配置指向独立 Files stream，Collaboration 消息流仍只承载原有消息事件
- **THEN** Files 不消费/不存储消息正文；Router 不订阅 Files stream；投递/权限负向测试拒绝跨 stream 访问

#### Scenario: 毒事件进入 DLQ
- **WHEN** Files 收到未知 event_type、不支持版本或畸形 payload 的事件
- **THEN** 事件先被持久发布到 Files DLQ 并仅在成功后 ACK；发布失败则 NAK/重试，不静默丢弃

### Requirement: 未确认对账与失败安全的 GC
Files SHALL 提供实际运行的 worker，对超过配置 horizon 仍未确认的预留通过 Collaboration 内部核验接口对账：活跃引用 SHALL 确认为已绑定，不活跃且版本未变的预留在短事务内释放；核验失败/超时 SHALL NOT 释放引用。GC SHALL 永不删除存在预留、确认引用或有效保留期的文件；无引用文件在可配置宽限后进入 `deleting`，先成功删除原对象与缩略图再删除 DB 行，失败保持 `deleting` 重试；对象删除对不存在对象视为成功。未绑定上传、上传失败、残留 staging 与孤儿对象 SHALL 在宽限后回收，ready 文件缺少对象时 SHALL 作为异常报错/告警而不是伪造内容；不得因长期未访问删除仍被引用的文件。Files SHALL 提供有界批处理/行锁，使 GC 与预留、确认/释放并发时不会误删；不提供用户直接删除已绑定文件或管理员的任意删除 API。

#### Scenario: 仍被引用的文件不被 GC
- **WHEN** 文件存在已确认或有效未确认引用，且超过任何宽限时间
- **THEN** GC 不把它置为 `deleting`、不删除对象或行

#### Scenario: 无引用文件在宽限后被回收
- **WHEN** 文件不再有任何引用、超过配置的释放宽限，且对象删除成功
- **THEN** Files 先删除对象再删除行；之后读取返回不可用，不留下可访问的 ready 文件

#### Scenario: 确认事件丢失后的对账
- **WHEN** 预留已建立但确认事件因消费者/发布故障丢失，Collaboration 当前事实仍显示该文件被引用
- **THEN** Files worker 在核验后将预留确认，文件继续受保护；核验不可用时保留预留，不释放、不删对象

#### Scenario: GC 与预留并发
- **WHEN** GC 选取某文件的同时 Collaboration 正在为该文件预留引用
- **THEN** 通过 Files 行锁/版本事务检查，最终要么 GC 放弃删除且引用建立，要么预留被拒绝；不存在标记删除后又出现可引用引用的半状态

#### Scenario: 对象删除失败后可恢复
- **WHEN** MinIO 在删除中间不可用或 Files worker 在 `deleting` 中途重启
- **THEN** 对象/行不被误报删除，后续 worker 重试完成清理；数据库不先于对象删除导致不可追踪孤儿

#### Scenario: ready 文件缺对象
- **WHEN** 数据库为 ready 但对象存储中对象缺失
- **THEN** 读取返回真实依赖/内部错误而非伪造字节或静默成功，Files 记录稳定告警并保留可供对账的事实

### Requirement: 服务健康、最小权限与凭据安全
Files server SHALL 通过 `/health/live` 与 `/health/ready` 暴露健康；`/health/ready` 必须真实探测 PostgreSQL 与 MinIO（`postgres` 与 `object_storage` 均为 required），任一不可用时返回 503，MinIO 恢复后重新可用；启动时若 MinIO bucket/凭据不可用或配置非法 SHALL 安全失败，不创建/修改对象存储桶。Files 每次外部请求 SHALL 经 Identity 内部会话验证（Files caller 只允许该必要接口）；内部调用只接受服务 token，不接受用户 token 或客户端伪造身份头；Files server SHALL NOT 依赖 Redis。错误和日志 SHALL NOT 输出 token、grant、数据库 URL、MinIO 凭据/endpoint 或对象 key，只输出稳定错误码与必要关联 ID。

#### Scenario: MinIO 故障时健康失败
- **WHEN** MinIO 被真实停止或 bucket/服务凭据不可用
- **THEN** Files `/health/ready` 返回 503 且 `object_storage` 非 ok，上传/下载失败为稳定依赖错误；MinIO 恢复后 ready 与真实操作恢复，文本聊天和其它服务不受无关影响

#### Scenario: 服务启动缺 bucket
- **WHEN** Files 以不存在或不可访问的 bucket 启动
- **THEN** 服务安全失败并输出固定诊断，不尝试创建桶或静默使用其它项目 bucket

#### Scenario: 调用方权限隔离
- **WHEN** Files 用 Identity 会话验证 caller、Collaboration 用错误的用户 token 调用 reserve、或 Files worker 用无 Files caller 权限的凭据调用引用核验
- **THEN** 相应调用被拒绝；Files 只允许 Identity 的会话验证接口，Files 的 reserve 只允许受信 Collaboration 服务，内部接口不接受用户 token

### Requirement: 收藏引用的 Files 侧接口就绪且不替代收藏关系
Files SHALL 在模型、内部 reserve 契约和 grant 验证中支持 `sticker_favorite` 引用类型（`ref_id` 为 user_id、`scope_id` 为空、版本取 Collaboration 提供的单调 `favorite_version`）以及对应 `sticker_favorite` 读取用途；相关文件 SHALL 仍须通过 Files 的安全位图校验。Files SHALL NOT 建立收藏关系、收藏列表、收藏 UI 或 `/sync` v4 页段；收藏资格/当前活跃收藏事实仍只归 Collaboration，且本变更不声称收藏用户链路已交付。

#### Scenario: 收藏引用接口契约
- **WHEN** 受信 Collaboration 以合法 file_id、user_id、`ref_version` 与安全位图的 owner/来源断言为 `sticker_favorite` 预留引用
- **THEN** Files 按版本规则持久化该未确认引用，并可按确认/释放事件处理；不安全位图或不合法请求被拒绝

#### Scenario: 收藏引用读用途验证
- **WHEN** Files 收到签名有效、用户/会话/文件匹配且 purpose 为 `sticker_favorite` 的未过期 grant
- **THEN** 仅当文件为已验证安全位图时允许读取；文件/用途不匹配被拒绝，Files 不推断收藏关系是否存在

#### Scenario: 收藏能力不在本变更面交付
- **WHEN** 客户端尝试在本次交付中访问收藏列表、添加/移除收藏 UI 或 v4 同步页段
- **THEN** 这些接口/页面不存在或不可用，Files 不提供第二套收藏状态，也不把引用表当成用户收藏授权
