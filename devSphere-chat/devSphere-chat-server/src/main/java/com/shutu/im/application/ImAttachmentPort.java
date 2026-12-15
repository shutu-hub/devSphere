package com.shutu.im.application;

import com.shutu.im.protocol.ImRequests;

import java.sql.Connection;
import java.sql.SQLException;
import java.util.List;

/**
 * 附件元数据校验端口。阶段二第五迭代由 OSS 内部接口实现；此前查本地 im_private_attachment。
 */
public interface ImAttachmentPort {

    void assertReadyOwnedAttachments(Connection conn, long ownerUserId, List<ImRequests.AttachmentRef> refs)
            throws SQLException;
}
