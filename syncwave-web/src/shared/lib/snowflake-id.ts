// Entity/reference IDs travel as strict positive signed-63-bit decimal strings.
// Keep the value as a string everywhere in the renderer: BigInt is only used
// for the range check and never replaces the string representation.
export const MAX_SNOWFLAKE_ID = 9223372036854775807n;
const SNOWFLAKE_ID = /^[1-9][0-9]{0,18}$/;
const SAFE_OPAQUE_ID = /^[A-Za-z0-9_.:-]{1,64}$/;

export function isSnowflakeId(value: unknown): value is string {
  return typeof value === 'string' && SNOWFLAKE_ID.test(value) && BigInt(value) <= MAX_SNOWFLAKE_ID;
}

// Numeric ordering for tie-breaks without converting the ID to a JS Number.
export function compareSnowflakeIds(left: string, right: string): number {
  const leftValue = BigInt(left);
  const rightValue = BigInt(right);
  return leftValue < rightValue ? -1 : leftValue > rightValue ? 1 : 0;
}

// Non-entity protocol values such as `client_msg_id` and `request_id` keep the
// existing opaque bounded whitelist; they are not Snowflake IDs.
export function isOpaqueId(value: unknown): value is string {
  return typeof value === 'string' && SAFE_OPAQUE_ID.test(value);
}
