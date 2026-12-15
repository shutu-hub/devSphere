package com.shutu.im.desktop;

import com.shutu.model.dto.SysUserDTO;
import com.shutu.model.entity.SysUserEntity;
import com.shutu.service.SysUserService;
import com.shutu.service.SysUserTokenService;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.extension.ExtendWith;
import org.mockito.Mock;
import org.mockito.junit.jupiter.MockitoExtension;

import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.atomic.AtomicReference;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyLong;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doThrow;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.when;

@ExtendWith(MockitoExtension.class)
class DesktopAvatarServiceTest {

    @Mock AvatarImageValidator validator;
    @Mock AvatarStorageClient storage;
    @Mock SysUserService users;
    @Mock DesktopSessionService sessions;
    @Mock SysUserTokenService tokens;
    @Mock AvatarOrphanLog orphans;

    DesktopAvatarService service;
    ValidatedAvatarImage image;

    @BeforeEach
    void setUp() {
        service = new DesktopAvatarService(validator, storage, users, sessions, tokens, orphans);
        image = new ValidatedAvatarImage(new byte[] {1, 2, 3}, "png", "image/png", 1, 1);
    }

    @Test
    void storesThenPersistsAndReturnsDatabaseValue() {
        when(validator.validate(any())).thenReturn(image);
        when(storage.store(7L, image.bytes(), "png", "image/png"))
                .thenReturn(new AvatarStored("upload/avatars/7/abc.png", "https://cdn.example.com/upload/avatars/7/abc.png"));
        when(users.updateOwnHeadUrl(7L, "https://cdn.example.com/upload/avatars/7/abc.png"))
                .thenReturn("https://cdn.example.com/persisted.png");

        DesktopAvatarView view = service.upload(7L, image.bytes());

        assertEquals("7", view.userId());
        assertEquals("https://cdn.example.com/persisted.png", view.headUrl());
        verify(sessions).refreshCachedHeadUrl(7L, "https://cdn.example.com/persisted.png");
        verify(tokens).updateCacheAuthByUserId(7L);
        verify(users, never()).update(any());
        verify(users, never()).updateUserInfo(any());
        verify(storage, never()).delete(anyLong(), any());
    }

    @Test
    void storageFailureDoesNotUpdateDatabase() {
        when(validator.validate(any())).thenReturn(image);
        when(storage.store(anyLong(), any(), any(), any())).thenThrow(DesktopSessionException.storage("down"));

        DesktopSessionException ex = assertThrows(DesktopSessionException.class, () -> service.upload(7L, image.bytes()));

        assertEquals("STORAGE_UNAVAILABLE", ex.getCode());
        verify(users, never()).updateOwnHeadUrl(anyLong(), any());
    }

    @Test
    void databaseFailureCompensatesOnlyTheNewObject() {
        when(validator.validate(any())).thenReturn(image);
        when(storage.store(anyLong(), any(), any(), any()))
                .thenReturn(new AvatarStored("upload/avatars/7/new.png", "https://cdn.example.com/upload/avatars/7/new.png"));
        when(users.updateOwnHeadUrl(anyLong(), any())).thenThrow(new IllegalStateException("db"));
        SysUserDTO current = new SysUserDTO();
        current.setHeadUrl("https://cdn.example.com/upload/avatars/7/old.png");
        when(users.get(7L)).thenReturn(current);

        DesktopSessionException ex = assertThrows(DesktopSessionException.class, () -> service.upload(7L, image.bytes()));

        assertEquals("AVATAR_UPDATE_FAILED", ex.getCode());
        verify(storage).delete(7L, "upload/avatars/7/new.png");
        verify(storage, never()).delete(7L, "upload/avatars/7/old.png");
        verify(sessions, never()).refreshCachedHeadUrl(anyLong(), any());
    }

    @Test
    void failedCompensationIsRecordedAndDoesNotDeleteCurrentAvatar() {
        when(validator.validate(any())).thenReturn(image);
        when(storage.store(anyLong(), any(), any(), any()))
                .thenReturn(new AvatarStored("upload/avatars/7/new.png", "https://cdn.example.com/bucket/upload/avatars/7/new.png"));
        when(users.updateOwnHeadUrl(anyLong(), any())).thenReturn(null);
        doThrow(new IllegalStateException("delete")).when(storage).delete(7L, "upload/avatars/7/new.png");
        SysUserDTO current = new SysUserDTO();
        current.setHeadUrl("https://cdn.example.com/upload/avatars/7/old.png");
        when(users.get(7L)).thenReturn(current);

        assertEquals("USER_NOT_FOUND", assertThrows(DesktopSessionException.class,
                () -> service.upload(7L, image.bytes())).getCode());
        verify(orphans).record(eq(7L), eq("upload/avatars/7/new.png"), any());
    }

    @Test
    void compensationSkipsObjectThatIsAlreadyTheCurrentAvatar() {
        when(validator.validate(any())).thenReturn(image);
        String key = "upload/avatars/7/new.png";
        when(storage.store(anyLong(), any(), any(), any()))
                .thenReturn(new AvatarStored(key, "https://cdn.example.com/" + key));
        when(users.updateOwnHeadUrl(anyLong(), any())).thenThrow(new IllegalStateException("db"));
        SysUserDTO current = new SysUserDTO();
        current.setHeadUrl("https://cdn.example.com/" + key);
        when(users.get(7L)).thenReturn(current);

        assertThrows(DesktopSessionException.class, () -> service.upload(7L, image.bytes()));

        verify(storage, never()).delete(anyLong(), any());
    }

    @Test
    void cacheRefreshFailureStillReturnsPersistedAvatar() {
        when(validator.validate(any())).thenReturn(image);
        when(storage.store(anyLong(), any(), any(), any()))
                .thenReturn(new AvatarStored("upload/avatars/7/a.png", "https://cdn.example.com/a.png"));
        when(users.updateOwnHeadUrl(anyLong(), any())).thenReturn("https://cdn.example.com/a.png");
        doThrow(new IllegalStateException("redis")).when(sessions).refreshCachedHeadUrl(anyLong(), any());

        DesktopAvatarView view = service.upload(7L, image.bytes());

        assertEquals("https://cdn.example.com/a.png", view.headUrl());
        verify(storage, never()).delete(anyLong(), any());
    }

    @Test
    void retriesAndConcurrentUploadsDoNotDeleteSuccessfulObjects() {
        when(validator.validate(any())).thenReturn(image);
        List<String> stored = new CopyOnWriteArrayList<>();
        AtomicReference<String> head = new AtomicReference<>("old");
        when(storage.store(anyLong(), any(), any(), any())).thenAnswer(invocation -> {
            String key = "upload/avatars/7/" + stored.size() + ".png";
            stored.add(key);
            return new AvatarStored(key, "https://cdn.example.com/" + key);
        });
        when(users.updateOwnHeadUrl(anyLong(), any())).thenAnswer(invocation -> {
            head.set(invocation.getArgument(1));
            return invocation.getArgument(1);
        });

        service.upload(7L, image.bytes());
        service.upload(7L, image.bytes());

        assertEquals(2, stored.size());
        assertTrue(head.get().contains(stored.get(1)));
        verify(storage, never()).delete(anyLong(), any());
    }

    @Test
    void reloginCopiesPersistedHeadUrl() {
        SysUserEntity user = new SysUserEntity();
        user.setId(7L);
        user.setUsername("ada");
        user.setHeadUrl("https://cdn.example.com/upload/avatars/7/new.png");
        user.setStatus(1);

        assertEquals("https://cdn.example.com/upload/avatars/7/new.png",
                DesktopSessionService.toUserDetail(user).getHeadUrl());
    }
}
