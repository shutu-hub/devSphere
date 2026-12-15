package com.shutu.im.application;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.scheduling.annotation.Scheduled;
import org.springframework.stereotype.Component;

/**
 * 通话收尾定时任务：响铃超时记未接、活跃静默记掉线。
 * 多节点并发执行安全（状态条件更新 + 受影响行数判定）。
 */
@Component
public class ImCallReaperTask {

    private static final Logger log = LoggerFactory.getLogger(ImCallReaperTask.class);

    private final ImCallCommandService commandService;
    private final int ringingTimeoutSeconds;
    private final int activeSilenceSeconds;

    public ImCallReaperTask(ImCallCommandService commandService,
                            @Value("${im.call.ringing-timeout-seconds:45}") int ringingTimeoutSeconds,
                            @Value("${im.call.active-silence-seconds:120}") int activeSilenceSeconds) {
        this.commandService = commandService;
        this.ringingTimeoutSeconds = ringingTimeoutSeconds > 0
                ? ringingTimeoutSeconds : ImCallCommandService.DEFAULT_RINGING_TIMEOUT_SECONDS;
        this.activeSilenceSeconds = activeSilenceSeconds > 0
                ? activeSilenceSeconds : ImCallCommandService.DEFAULT_ACTIVE_SILENCE_SECONDS;
    }

    @Scheduled(fixedDelayString = "${im.call.reap-ms:5000}", initialDelayString = "${im.call.reap-initial-ms:15000}")
    public void reap() {
        try {
            int ended = commandService.reapTimeouts(ringingTimeoutSeconds, activeSilenceSeconds);
            if (ended > 0) {
                log.info("call reaper ended {} stale sessions", ended);
            }
        } catch (Exception ex) {
            log.warn("call reaper tick failed", ex);
        }
    }
}
