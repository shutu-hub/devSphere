import { randomBytes } from 'node:crypto';
import { mkdir, open, rename, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { safeStorage } from 'electron';

type Credential = { key: string; model: string };

export function parseCredential(input: unknown): Credential | null {
  if (!input || typeof input !== 'object' || Array.isArray(input) || Object.keys(input).length !== 2) return null;
  const value = input as Record<string, unknown>;
  if (typeof value.key !== 'string' || !/^[\x21-\x7e]{12,512}$/.test(value.key) ||
      typeof value.model !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9._:-]{0,95}$/.test(value.model)) return null;
  return { key: value.key, model: value.model };
}

export async function readCredential(directory: string): Promise<Credential | null> {
  let file;
  try { file = await open(path.join(directory, 'credential.v1'), 'r'); }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
    throw new Error('agent_credential_read_failed');
  }
  try {
    if (!safeStorage.isEncryptionAvailable()) throw new Error('agent_encryption_unavailable');
    const buffer = Buffer.alloc(8193);
    const { bytesRead } = await file.read(buffer);
    if (bytesRead > 8192 || bytesRead === 0) throw new Error('agent_credential_read_failed');
    const result = parseCredential(JSON.parse(safeStorage.decryptString(buffer.subarray(0, bytesRead))));
    if (!result) throw new Error('agent_credential_read_failed');
    return result;
  } catch (error) {
    if (error instanceof Error && error.message === 'agent_encryption_unavailable') throw error;
    throw new Error('agent_credential_read_failed');
  } finally {
    await file.close();
  }
}

export async function saveCredential(directory: string, input: Credential) {
  if (!safeStorage.isEncryptionAvailable()) throw new Error('agent_encryption_unavailable');
  const temporary = path.join(directory, `credential-${randomBytes(12).toString('hex')}.tmp`);
  try {
    await mkdir(directory, { recursive: true });
    await writeFile(temporary, safeStorage.encryptString(JSON.stringify(input)), { flag: 'wx', mode: 0o600 });
    await rename(temporary, path.join(directory, 'credential.v1'));
  } catch {
    await rm(temporary, { force: true }).catch(() => {});
    throw new Error('agent_credential_write_failed');
  }
}
