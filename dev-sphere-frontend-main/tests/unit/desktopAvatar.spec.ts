import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import {
  AVATAR_MAX_BYTES,
  createAppError
} from '../../shared/contracts'
import {
  avatarUploadErrorMessage,
  resolveAvatarMime,
  uploadMyAvatar,
  validateAvatarFile
} from '../../src/services/desktopAvatarService'
import { useSessionStore } from '../../src/stores/sessionStore'

const uploadAvatar = vi.fn()

vi.mock('../../src/platform', () => ({
  getPlatform: () => ({
    kind: 'fixture',
    session: {
      uploadAvatar
    }
  })
}))

function makeFile(name: string, type: string, size: number, content = 'avatar'): File {
  const bytes = new TextEncoder().encode(content)
  const file = new File([bytes], name, { type })
  Object.defineProperty(file, 'size', { value: size })
  if (typeof file.arrayBuffer !== 'function') {
    Object.defineProperty(file, 'arrayBuffer', {
      value: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength)
    })
  }
  return file
}

describe('desktopAvatarService', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    uploadAvatar.mockReset()
    const session = useSessionStore()
    session.snapshot = {
      status: 'authenticated',
      user: { id: '10001', displayName: '阿飞', avatarUrl: '' },
      sessionId: 'ds_1',
      restoredAt: Date.now(),
      ephemeralOnly: true,
      source: 'fixture'
    }
    session.generation = 1
  })

  it('resolves mime from extension when type is empty', () => {
    expect(resolveAvatarMime(makeFile('a.PNG', '', 12))).toBe('image/png')
    expect(resolveAvatarMime(makeFile('a.webp', 'image/webp', 12))).toBe('image/webp')
  })

  it('rejects empty, oversized, and unsupported files', () => {
    expect(() => validateAvatarFile(null)).toThrow()
    expect(() => validateAvatarFile(makeFile('a.png', 'image/png', 0))).toThrow(/空/)
    expect(() =>
      validateAvatarFile(makeFile('a.png', 'image/png', AVATAR_MAX_BYTES + 1))
    ).toThrow(/5MB/)
    expect(() => validateAvatarFile(makeFile('a.gif', 'image/gif', 100))).toThrow(/JPEG/)
  })

  it('maps backend error codes to readable messages', () => {
    expect(
      avatarUploadErrorMessage(createAppError('FILE_TOO_LARGE', 'raw', { status: 413 }))
    ).toBe('图片不能超过 5MB')
    expect(
      avatarUploadErrorMessage(createAppError('STORAGE_UNAVAILABLE', 'raw', { status: 503 }))
    ).toContain('存储')
    expect(
      avatarUploadErrorMessage(createAppError('unauthorized', 'x', { status: 401 }))
    ).toContain('登录')
  })

  it('uploads via desktop session.uploadAvatar and patches current user', async () => {
    uploadAvatar.mockResolvedValue({
      userId: '10001',
      headUrl: 'https://cdn.example.com/devsphere/upload/avatars/10001/a.png',
      user: {
        id: '10001',
        displayName: '阿飞',
        avatarUrl: 'https://cdn.example.com/devsphere/upload/avatars/10001/a.png'
      }
    })

    const file = makeFile('avatar.png', 'image/png', 128, 'png')
    const result = await uploadMyAvatar(file)

    expect(uploadAvatar).toHaveBeenCalledTimes(1)
    const arg = uploadAvatar.mock.calls[0][0]
    expect(arg.mime).toBe('image/png')
    expect(arg.bytes?.byteLength).toBeGreaterThan(0)
    expect(result.headUrl).toContain('/avatars/10001/')
    expect(useSessionStore().snapshot.user?.avatarUrl).toBe(result.headUrl)
  })

  it('rejects success without headUrl', async () => {
    uploadAvatar.mockResolvedValue({
      userId: '10001',
      headUrl: '',
      user: { id: '10001', displayName: '阿飞' }
    })
    await expect(uploadMyAvatar(makeFile('a.jpg', 'image/jpeg', 32))).rejects.toMatchObject({
      code: 'protocol_error'
    })
  })

  it('drops late success after account generation changes', async () => {
    uploadAvatar.mockImplementation(async () => {
      useSessionStore().generation += 1
      return {
        userId: '10001',
        headUrl: 'https://cdn.example.com/a.png',
        user: { id: '10001', displayName: '阿飞', avatarUrl: 'https://cdn.example.com/a.png' }
      }
    })
    await expect(uploadMyAvatar(makeFile('a.jpg', 'image/jpeg', 32))).rejects.toMatchObject({
      code: 'stale_session'
    })
    expect(useSessionStore().snapshot.user?.avatarUrl).toBe('')
  })
})
