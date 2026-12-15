package com.shutu.im.messaging;

import com.shutu.im.application.ImEventWriter;
import com.shutu.im.domain.ImActor;
import com.shutu.im.persistence.ImEventRecord;
import com.shutu.im.protocol.ImEventType;
import com.shutu.im.protocol.ImWsFrame;
import com.shutu.im.ws.ImWsV2Service;
import lombok.RequiredArgsConstructor;
import lombok.extern.slf4j.Slf4j;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.stereotype.Service;

import javax.sql.DataSource;
import java.sql.Connection;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;

/**
 * 将已发布事件投递到本机连接。慢连接跳过，不阻塞发布线程。
 */
@Slf4j
@Service
@RequiredArgsConstructor
public class ImEventFanoutService {

    private final DataSource dataSource;
    private final ImEventProjector projector;
    private final ImWsV2Service wsV2Service;
    private final ImConnectionLease connectionLease;

    public void deliver(ImEventRecord event) {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            List<Long> audience = resolveAudience(conn, event);
            for (Long userId : audience) {
                var view = projector.projectOrNull(conn, ImActor.ofUser(userId), event);
                if (view == null) {
                    continue;
                }
                ImEventType type;
                try {
                    type = ImEventType.valueOf(event.eventType());
                } catch (Exception e) {
                    continue;
                }
                ImWsFrame frame = ImWsFrame.event(type, view.eventId(), view.scope(), view.scopeId(),
                        view.eventSeq(), view.data());
                wsV2Service.pushToUserNonBlocking(userId, frame);
            }
        } catch (Exception ex) {
            log.warn("fanout failed eventId={}: {}", event.eventId(), ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public List<String> remoteNodeIds(long userId, String localNodeId) {
        return connectionLease.nodeIds(userId).stream()
                .filter(n -> n != null && !n.equals(localNodeId))
                .distinct()
                .toList();
    }

    private List<Long> resolveAudience(Connection conn, ImEventRecord event) throws Exception {
        Set<Long> ids = new LinkedHashSet<>();
        if (ImEventWriter.SCOPE_USER.equals(event.scopeType())) {
            ids.add(event.scopeId());
            return new ArrayList<>(ids);
        }
        try (PreparedStatement ps = conn.prepareStatement("""
                SELECT user_id FROM dev_sphere_user_room_relate
                WHERE room_id=? AND (membership_status IS NULL OR membership_status='ACTIVE')
                """)) {
            ps.setLong(1, event.scopeId());
            try (ResultSet rs = ps.executeQuery()) {
                while (rs.next()) {
                    ids.add(rs.getLong(1));
                }
            }
        }
        return new ArrayList<>(ids);
    }
}
