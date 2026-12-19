use serde_json::json;
use std::{env, time::Duration};

fn required(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    env::var(name).map_err(|_| format!("missing {name}").into())
}

/// Read-only fixture for S4 evidence: print the last N real JetStream messages
/// of a stream using the setup credential. Never used by business services.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = required("SYNCWAVE_NATS_URL")?;
    let password = required("NATS_SETUP_PASSWORD")?;
    let setup_user = env::var("SYNCWAVE_NATS_SETUP_USER").unwrap_or_else(|_| "setup".into());
    let mut args = env::args().skip(1);
    let stream_name = args
        .next()
        .unwrap_or_else(|| "SYNCWAVE_REALTIME_DLQ".into());
    let count: u64 = args
        .next()
        .unwrap_or_else(|| "5".into())
        .parse()
        .map_err(|_| "invalid count")?;
    let client = async_nats::ConnectOptions::new()
        .user_and_password(setup_user, password)
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&url)
        .await
        .map_err(|_| "setup NATS connection failed")?;
    let js = async_nats::jetstream::new(client);
    let mut stream = js
        .get_stream(&stream_name)
        .await
        .map_err(|_| "stream not found")?;
    let info = stream.info().await.map_err(|_| "stream info failed")?;
    let last_seq = info.state.last_sequence;
    let first = last_seq
        .saturating_sub(count.saturating_sub(1))
        .max(info.state.first_sequence);
    println!(
        "{}",
        json!({
            "stream": stream_name,
            "messages": info.state.messages,
            "first_seq": info.state.first_sequence,
            "last_seq": last_seq,
            "subjects": info.config.subjects,
        })
    );
    for seq in first..=last_seq {
        let Ok(message) = stream.get_raw_message(seq).await else {
            break;
        };
        let payload: serde_json::Value = serde_json::from_slice(&message.payload)
            .unwrap_or_else(|_| json!({"raw_bytes": message.payload.len()}));
        println!(
            "{}",
            json!({
                "seq": seq,
                "subject": message.subject.to_string(),
                "headers": message.headers.iter().map(|(name, value)| {
                    (
                        name.to_string(),
                        value
                            .iter()
                            .map(|value| value.as_str().to_string())
                            .collect::<Vec<_>>(),
                    )
                }).collect::<std::collections::BTreeMap<_, _>>(),
                "payload": payload,
            })
        );
    }
    Ok(())
}
