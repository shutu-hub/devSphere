package com.shutu.im.domain;

import com.shutu.commons.security.user.SecurityUser;
import com.shutu.im.protocol.ImErrorCode;
import com.shutu.im.protocol.ImProtocolException;

/**
 * 从安全上下文构造 {@link ImActor}。
 */
public final class ImActors {

    private ImActors() {
    }

    public static ImActor requireCurrent() {
        Long userId = SecurityUser.getUserId();
        if (userId == null || userId <= 0) {
            throw new ImProtocolException(ImErrorCode.AUTH_REQUIRED, "login required");
        }
        return ImActor.ofUser(userId);
    }
}
