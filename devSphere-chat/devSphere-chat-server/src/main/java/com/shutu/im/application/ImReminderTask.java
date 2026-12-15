package com.shutu.im.application;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.scheduling.annotation.Scheduled;
import org.springframework.stereotype.Component;

/**
 * 消息提醒到期扫描。多节点并发安全：条件更新抢占后才写事件。
 */
@Component
public class ImReminderTask {

    private static final Logger log = LoggerFactory.getLogger(ImReminderTask.class);

    private final ImReminderService reminderService;

    public ImReminderTask(ImReminderService reminderService) {
        this.reminderService = reminderService;
    }

    @Scheduled(fixedDelayString = "${im.message.reminder.scan-ms:30000}",
            initialDelayString = "${im.message.reminder.scan-initial-ms:20000}")
    public void scan() {
        try {
            int fired = reminderService.fireDue(200);
            if (fired > 0) {
                log.info("reminder scan fired {} reminders", fired);
            }
        } catch (Exception ex) {
            log.warn("reminder scan tick failed", ex);
        }
    }
}
