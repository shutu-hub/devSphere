package com.shutu.cloud;

import org.junit.jupiter.api.Test;

import java.util.concurrent.atomic.AtomicInteger;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

class MinioBucketInitTest {

    @Test
    void concurrentCreateIsIdempotent() {
        AtomicInteger makes = new AtomicInteger();
        assertDoesNotThrow(() -> MinioBucketInit.ensure("devsphere", new MinioBucketInit.BucketOps() {
            boolean exists;

            @Override
            public boolean exists(String bucket) {
                return exists;
            }

            @Override
            public void make(String bucket) {
                if (makes.incrementAndGet() == 1) {
                    exists = true;
                    throw new RuntimeException("BucketAlreadyOwnedByYou");
                }
            }
        }));
        assertEquals(1, makes.get());
    }

    @Test
    void permissionDeniedIsMapped() {
        MinioOperationException ex = assertThrows(MinioOperationException.class,
                () -> MinioBucketInit.ensure("devsphere", new MinioBucketInit.BucketOps() {
                    @Override
                    public boolean exists(String bucket) {
                        return false;
                    }

                    @Override
                    public void make(String bucket) {
                        throw new RuntimeException("AccessDenied");
                    }
                }));
        assertEquals(MinioOperationException.Kind.DENIED, ex.getKind());
    }
}
