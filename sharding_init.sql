-- ----------------------------
-- 数据库分表初始化脚本 (dev_sphere_message)
-- 本脚本创建 3 个物理分表，结构与原消息表完全一致
-- ----------------------------

SET NAMES utf8mb4;
SET FOREIGN_KEY_CHECKS = 0;

-- 创建分表 0
DROP TABLE IF EXISTS `dev_sphere_message_0`;
CREATE TABLE `dev_sphere_message_0` LIKE `dev_sphere_message`;

-- 创建分表 1
DROP TABLE IF EXISTS `dev_sphere_message_1`;
CREATE TABLE `dev_sphere_message_1` LIKE `dev_sphere_message`;

-- 创建分表 2
DROP TABLE IF EXISTS `dev_sphere_message_2`;
CREATE TABLE `dev_sphere_message_2` LIKE `dev_sphere_message`;

-- 注意：创建物理表后，数据迁移逻辑需根据 room_id % 3 进行处理
SET FOREIGN_KEY_CHECKS = 1;
