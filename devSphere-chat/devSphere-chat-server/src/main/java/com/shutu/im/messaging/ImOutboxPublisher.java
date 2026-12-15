package com.shutu.im.messaging;

import com.shutu.im.persistence.ImEventRecord;
import lombok.extern.slf4j.Slf4j;
import org.springframework.beans.factory.ObjectProvider;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.datasource.DataSourceUtils;
import org.springframework.scheduling.annotation.Scheduled;
import org.springframework.stereotype.Component;

import javax.sql.DataSource;
import java.sql.Connection;
import java.time.Instant;
import java.time.temporal.ChronoUnit;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 扫描 PENDING 事件、租约领取、发布到总线。发布失败不回滚已提交业务事务。
 */
@Slf4j
@Component
public class ImOutboxPublisher {

    private final DataSource dataSource;
    private final ImEventBroker broker;
    private final String owner;
    private final int batchSize;
    private final int retainPublishedDays;
    private final AtomicBoolean running = new AtomicBoolean(false);

    @Autowired
    public ImOutboxPublisher(DataSource dataSource,
                             ObjectProvider<ImEventBroker> broker,
                             @Value("${devsphere.server.node-id:local}") String nodeId,
                             @Value("${im.outbox.batch-size:50}") int batchSize,
                             @Value("${im.outbox.retain-published-days:14}") int retainPublishedDays) {
        this.dataSource = dataSource;
        ImEventBroker resolved = broker == null ? null : broker.getIfAvailable();
        this.broker = resolved == null ? new InMemoryImEventBroker() : resolved;
        this.owner = nodeId + ":" + UUID.randomUUID().toString().substring(0, 8);
        this.batchSize = batchSize;
        this.retainPublishedDays = retainPublishedDays;
    }

    /** 测试用：固定 owner 与 broker。 */
    public ImOutboxPublisher(DataSource dataSource, ImEventBroker broker, String owner) {
        this.dataSource = dataSource;
        this.broker = broker;
        this.owner = owner;
        this.batchSize = 50;
        this.retainPublishedDays = 14;
    }

    public String owner() {
        return owner;
    }

    public ImEventBroker broker() {
        return broker;
    }

    public void kick() {
        drainOnce();
    }

    @Scheduled(fixedDelayString = "${im.outbox.poll-ms:1000}")
    public void scheduledDrain() {
        drainOnce();
    }

    @Scheduled(fixedDelayString = "${im.outbox.purge-ms:3600000}")
    public void scheduledPurge() {
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            ImOutboxStore.purgePublished(conn, Instant.now().minus(retainPublishedDays, ChronoUnit.DAYS));
        } catch (Exception ex) {
            log.warn("outbox purge failed: {}", ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
        }
    }

    public int drainOnce() {
        if (!running.compareAndSet(false, true)) {
            return 0;
        }
        int published = 0;
        Connection conn = DataSourceUtils.getConnection(dataSource);
        try {
            List<ImEventRecord> claimed = ImOutboxStore.claim(conn, owner, batchSize);
            for (ImEventRecord event : claimed) {
                try {
                    broker.publish(event);
                    if (ImOutboxStore.markPublished(conn, event.eventId(), owner)) {
                        published++;
                    }
                } catch (Exception ex) {
                    log.warn("outbox publish failed eventId={} attempts={}: {}",
                            event.eventId(), event.publishAttempts(), ex.getMessage());
                    ImOutboxStore.markFailed(conn, event.eventId(), owner, event.publishAttempts());
                }
            }
        } catch (Exception ex) {
            log.warn("outbox drain failed: {}", ex.getMessage());
        } finally {
            DataSourceUtils.releaseConnection(conn, dataSource);
            running.set(false);
        }
        return published;
    }
}
