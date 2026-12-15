package com.shutu.im.avatar;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.node.ArrayNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import com.fasterxml.jackson.databind.ObjectMapper;

public final class AvatarBucketPolicy {

    public static final String SID = "DevSphereAvatarPublicRead";

    private AvatarBucketPolicy() {
    }

    public static String merge(String existing, String bucket, String avatarPrefix) {
        if (!AvatarObjectKeys.isSafeBucket(bucket)) {
            throw new IllegalArgumentException("bucket invalid");
        }
        String prefix = AvatarObjectKeys.normalizePrefix(avatarPrefix);
        if (prefix.isEmpty()) {
            throw new IllegalArgumentException("prefix invalid");
        }
        String resource = "arn:aws:s3:::" + bucket + "/" + prefix + "/*";
        ObjectMapper mapper = new ObjectMapper();
        ObjectNode root;
        if (existing == null || existing.isBlank()) {
            root = mapper.createObjectNode();
            root.put("Version", "2012-10-17");
            root.putArray("Statement");
        } else {
            try {
                JsonNode parsed = mapper.readTree(existing);
                if (!(parsed instanceof ObjectNode objectNode)) {
                    throw new IllegalArgumentException("bucket policy could not be merged");
                }
                root = objectNode;
            } catch (IllegalArgumentException ex) {
                throw ex;
            } catch (Exception ex) {
                throw new IllegalArgumentException("bucket policy could not be merged");
            }
        }
        JsonNode statementNode = root.get("Statement");
        ArrayNode statements;
        if (statementNode == null || statementNode.isNull()) {
            statements = root.putArray("Statement");
        } else if (statementNode instanceof ArrayNode arrayNode) {
            statements = arrayNode;
        } else {
            throw new IllegalArgumentException("bucket policy could not be merged");
        }
        for (JsonNode statement : statements) {
            JsonNode sid = statement.get("Sid");
            if (sid != null && SID.equals(sid.asText())) {
                return existing == null ? "" : existing;
            }
        }
        ObjectNode allow = mapper.createObjectNode();
        allow.put("Sid", SID);
        allow.put("Effect", "Allow");
        allow.put("Principal", "*");
        allow.putArray("Action").add("s3:GetObject");
        allow.putArray("Resource").add(resource);
        statements.add(allow);
        if (!root.hasNonNull("Version")) {
            root.put("Version", "2012-10-17");
        }
        try {
            return mapper.writeValueAsString(root);
        } catch (Exception ex) {
            throw new IllegalArgumentException("bucket policy could not be merged");
        }
    }
}
