const encoder = new TextEncoder();

export const MAX_MESSAGE_CONTENT_BYTES = 64 * 1024;
export const MAX_MESSAGE_WIRE_BYTES = 512 * 1024;

export function utf8ByteLength(value: string): number {
  return encoder.encode(value).length;
}
