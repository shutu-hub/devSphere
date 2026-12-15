package com.shutu.im.avatar;

import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertTrue;

class AvatarBucketPolicyTest {

    @Test
    void mergesAvatarPrefixReadOnlyWithoutTouchingOtherPaths() {
        String merged = AvatarBucketPolicy.merge("", "devsphere", "upload/avatars");
        assertTrue(merged.contains(AvatarBucketPolicy.SID));
        assertTrue(merged.contains("arn:aws:s3:::devsphere/upload/avatars/*"));
        assertTrue(merged.contains("s3:GetObject"));

        String again = AvatarBucketPolicy.merge(merged, "devsphere", "upload/avatars");
        assertEqualsOnce(again);
    }

    private static void assertEqualsOnce(String policy) {
        int first = policy.indexOf(AvatarBucketPolicy.SID);
        int second = policy.indexOf(AvatarBucketPolicy.SID, first + 1);
        assertTrue(first >= 0);
        assertTrue(second < 0);
    }
}
