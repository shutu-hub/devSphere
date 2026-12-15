package com.shutu.model.entity;

import com.baomidou.mybatisplus.annotation.IdType;
import com.baomidou.mybatisplus.annotation.TableField;
import com.baomidou.mybatisplus.annotation.TableId;
import com.baomidou.mybatisplus.annotation.TableName;
import lombok.AllArgsConstructor;
import lombok.Builder;
import lombok.Data;
import lombok.NoArgsConstructor;

import java.io.Serializable;
import java.util.Date;

/**
 * 消息表
 */
@TableName(value = "dev_sphere_message")
@Data
@Builder
@AllArgsConstructor
@NoArgsConstructor
public class Message implements Serializable {
    /**
     * id
     */
    @TableId(type = IdType.AUTO)
    private Long id;

    private Long serverMsgId;

    /** 房间内消息序号（对外 messageSeq） */
    private Long roomSeq;

    /** 消息版本 */
    private Integer messageVersion;

    /**
     * 客户端临时ID (幂等去重) → 协议 clientMessageId
     */
    private String tempId;

    /**
     * 会话表id
     */
    private Long roomId;

    /**
     * 消息发送者uid
     */
    private Long fromUid;

    /**
     * 消息内容
     */
    private String content;

    /** 结构化正文 JSON */
    private String bodyJson;

    /** 搜索文本 */
    private String searchText;

    /**
     * 回复的消息内容
     */
    private Long replyMsgId;

    /**
     * 消息状态 0正常 1删除
     */
    private Integer status;

    /** 撤回时间 */
    private Date recalledAt;

    /**
     * 与回复的消息间隔多少条
     */
    private Integer gapCount;

    /**
     * 消息类型 1正常文本 2.撤回消息 3.图片 4.语音 5.视频 6.文件
     */
    private Integer type;

    /**
     * 扩展信息
     */
    private Object extra;

    /**
     * 创建时间
     */
    private Date createTime;

    /**
     * 修改时间
     */
    private Date updateTime;

    @TableField(exist = false)
    private static final long serialVersionUID = 1L;
}