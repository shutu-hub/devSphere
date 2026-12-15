package com.shutu.im.protocol;

import java.util.List;

/**
 * 联系人标签请求体。
 */
public final class ImContactRequests {

    private ImContactRequests() {
    }

    public record CreateContactTag(
            String name,
            String color
    ) {
    }

    public record UpdateContactTag(
            String name,
            String color
    ) {
    }

    /** 全量替换某位好友的标签集合。 */
    public record SetContactTags(
            List<String> tagIds
    ) {
    }
}
