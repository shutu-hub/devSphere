use rand::RngCore;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    fmt,
    str::FromStr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const INSTANCE_ENV: &str = "SYNCWAVE_SNOWFLAKE_INSTANCE_ID";
pub const MAX_INSTANCE_ID: u16 = (1 << 13) - 1;
const TICK_NANOS: u128 = 10_000_000;
const NAMESPACE_BITS: u16 = 3;
const _: () = assert!(NAMESPACE_BITS + 13 == 16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdError {
    InvalidId,
    InvalidInstance,
    TimeUnavailable,
    InitFailed,
    GenerateFailed,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IdError::InvalidId => "invalid_snowflake_id",
            IdError::InvalidInstance => "invalid_snowflake_instance_id",
            IdError::TimeUnavailable => "snowflake_time_unavailable",
            IdError::InitFailed => "snowflake_generator_init_failed",
            IdError::GenerateFailed => "snowflake_generation_failed",
        })
    }
}

impl std::error::Error for IdError {}

/// Positive signed 64-bit Sonyflake ID. JSON uses a decimal string so
/// JavaScript never has to round it through a double precision number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, sqlx::Type)]
#[sqlx(transparent)]
pub struct SnowflakeId(i64);

impl SnowflakeId {
    pub fn from_raw(value: i64) -> Result<Self, IdError> {
        if value > 0 {
            Ok(Self(value))
        } else {
            Err(IdError::InvalidId)
        }
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for SnowflakeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for SnowflakeId {
    type Err = IdError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let bytes = value.as_bytes();
        if bytes.is_empty() || bytes[0] == b'0' || !bytes.iter().all(u8::is_ascii_digit) {
            return Err(IdError::InvalidId);
        }
        let parsed = value.parse::<i64>().map_err(|_| IdError::InvalidId)?;
        Self::from_raw(parsed)
    }
}

impl Serialize for SnowflakeId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> Deserialize<'de> for SnowflakeId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = SnowflakeId;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a decimal Sonyflake id string")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                SnowflakeId::from_str(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Visitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum IdNamespace {
    Test = 0,
    Identity = 1,
    Collaboration = 2,
    Realtime = 3,
    Files = 4,
    Notifications = 5,
    Social = 6,
    Platform = 7,
}

/// Parse and range-check `SYNCWAVE_SNOWFLAKE_INSTANCE_ID` (0..=8191).
pub fn parse_instance_id(value: &str) -> Result<u16, IdError> {
    let bytes = value.as_bytes();
    if bytes.is_empty()
        || !bytes.iter().all(u8::is_ascii_digit)
        || (bytes.len() > 1 && bytes[0] == b'0')
    {
        return Err(IdError::InvalidInstance);
    }
    let parsed = value.parse::<u16>().map_err(|_| IdError::InvalidInstance)?;
    if parsed > MAX_INSTANCE_ID {
        return Err(IdError::InvalidInstance);
    }
    Ok(parsed)
}

/// Process-owned generator. Sonyflake itself is thread-safe; cloning shares
/// the same internal state, so one generator per process/namespace is enough.
#[derive(Clone)]
pub struct IdGenerator {
    inner: sonyflake::Sonyflake,
}

impl IdGenerator {
    pub fn new(namespace: IdNamespace, instance_id: u16) -> Result<Self, IdError> {
        if instance_id > MAX_INSTANCE_ID {
            return Err(IdError::InvalidInstance);
        }
        // 3-bit namespace + 13-bit instance = Sonyflake's 16-bit machine id.
        let machine_id = ((namespace as u16) << 13) | instance_id;
        let provider =
            || -> Result<u16, Box<dyn std::error::Error + Send + Sync>> { Ok(machine_id) };
        let inner = sonyflake::Sonyflake::builder()
            .machine_id(&provider)
            .finalize()
            .map_err(|_| IdError::InitFailed)?;
        // Reusing a worker after a process restart must not collide inside the
        // same 10ms Sonyflake tick.
        wait_for_next_tick()?;
        Ok(Self { inner })
    }

    pub fn next(&self) -> Result<SnowflakeId, IdError> {
        let id = self.inner.next_id().map_err(|_| IdError::GenerateFailed)?;
        let value = i64::try_from(id.to_u64()).map_err(|_| IdError::GenerateFailed)?;
        SnowflakeId::from_raw(value)
    }
}

fn wait_for_next_tick() -> Result<(), IdError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| IdError::TimeUnavailable)?
        .as_nanos();
    let wait_nanos = (TICK_NANOS - (elapsed % TICK_NANOS)) + 1_000_000;
    std::thread::sleep(Duration::from_nanos(wait_nanos as u64));
    Ok(())
}

/// Non-entity correlation value (request/error/trace correlation). It is not a
/// Snowflake business ID; it only needs to be unpredictable and non-UUID.
pub fn random_correlation_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_strict_decimal_strings() {
        let id = SnowflakeId::from_raw(9_223_372_036_854_775_807).unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"9223372036854775807\"");
        assert_eq!(serde_json::from_str::<SnowflakeId>(&json).unwrap(), id);
        for invalid in [
            "0",
            "01",
            "-1",
            "+1",
            " 1",
            "1 ",
            "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "9223372036854775808",
            "",
        ] {
            assert!(invalid.parse::<SnowflakeId>().is_err(), "{invalid}");
        }
        assert!(serde_json::from_str::<SnowflakeId>("1").is_err());
    }

    #[test]
    fn instance_ids_are_bounded_and_strict() {
        assert_eq!(parse_instance_id("0").unwrap(), 0);
        assert_eq!(parse_instance_id("8191").unwrap(), 8191);
        for invalid in ["", "00", "01", "8192", "65535", "-1", "+1", "abc"] {
            assert!(parse_instance_id(invalid).is_err(), "{invalid}");
        }
        assert!(IdGenerator::new(IdNamespace::Identity, 8192).is_err());
    }

    #[test]
    fn worker_uses_low_machine_id_bits_and_generation_is_unique() {
        let generator = IdGenerator::new(IdNamespace::Identity, 7).unwrap();
        let id = generator.next().unwrap();
        assert_eq!((id.get() as u64 & 0xffff) as u16, (1u16 << 13) | 7);

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let generator = generator.clone();
                std::thread::spawn(move || {
                    (0..100)
                        .map(|_| generator.next().unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut unique = HashSet::new();
        for handle in handles {
            for id in handle.join().unwrap() {
                assert!(id.get() > 0);
                assert!(unique.insert(id));
            }
        }
        assert_eq!(unique.len(), 400);
    }

    #[test]
    fn reused_worker_restarts_in_a_new_tick() {
        let first = IdGenerator::new(IdNamespace::Test, 15).unwrap();
        let first_id = first.next().unwrap();
        drop(first);
        let restarted = IdGenerator::new(IdNamespace::Test, 15).unwrap();
        let restarted_id = restarted.next().unwrap();
        assert!(restarted_id > first_id);
        assert_eq!((restarted_id.get() as u64 & 0xffff) as u16, 15);
    }

    #[test]
    fn random_correlation_values_are_hex_not_uuid() {
        let id = random_correlation_id();
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!id.contains('-'));
    }
}
