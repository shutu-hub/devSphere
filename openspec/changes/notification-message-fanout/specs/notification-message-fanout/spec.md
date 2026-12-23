## ADDED Requirements

### Requirement: 消息级持久通知来源

Collaboration SHALL 为每条启用离线推送的历史持久消息提交一个通知事件，Realtime Push MUST 独立确认在线投递。

#### Scenario: 持久发送与通知阻塞

- **WHEN** 消息提交且通知 Worker 关闭或通知流满
- **THEN** 在线投递与持久消息同步仍在原验收预算内
- **AND** 扇出来源留在可观察、可恢复的持久状态

### Requirement: 分页展开且重新校验权限

Notifications SHALL 通过受限内部接口读取当前允许通知的用户，并依据自身有效设备状态展开；同一消息重投 MUST 保持任务幂等。

#### Scenario: 无设备与重投

- **WHEN** 已提交消息没有可派发设备，或消息级事件重复投递
- **THEN** 只保留一个消息级来源，不产生无效的逐用户意图

#### Scenario: 失权后恢复

- **WHEN** 展开前或派发前发生撤回、失权、退群、清除、隐藏或关系阻断
- **THEN** 已不具备资格的目标不收到通知内容

#### Scenario: 展开中断与毒消息

- **WHEN** Worker 在两页之间退出，或收到不可解码的消息
- **THEN** 已提交游标可恢复且不会重复派生，毒消息只有落下脱敏死信后才确认
