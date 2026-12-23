// Client-generated opaque idempotency key (`client_msg_id`): 16 CSPRNG bytes
// rendered as 32 lowercase hex characters. It satisfies the existing opaque
// id whitelist (`[A-Za-z0-9_.:-]{1,64}`) and is neither a Snowflake entity ID
// nor a hyphenated legacy identifier. The same value is persisted and reused across retries.
export function createClientMsgId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
}
