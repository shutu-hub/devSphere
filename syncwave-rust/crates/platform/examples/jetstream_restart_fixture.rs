use futures_util::StreamExt;
use std::{env, time::Duration};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let phase = env::var("SYNCWAVE_FIXTURE_PHASE")
        .map_err(|_| "missing SYNCWAVE_FIXTURE_PHASE (prepare/resume)")?;
    let id = env::var("SYNCWAVE_FIXTURE_ID").map_err(|_| "missing SYNCWAVE_FIXTURE_ID")?;
    if id.is_empty() || id.len() > 40 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("invalid fixture id".into());
    }
    let endpoint =
        env::var("SYNCWAVE_TEST_NATS_URL").map_err(|_| "missing SYNCWAVE_TEST_NATS_URL")?;
    let password =
        env::var("NATS_FIXTURE_PASSWORD").map_err(|_| "missing NATS_FIXTURE_PASSWORD")?;
    let client = async_nats::ConnectOptions::new()
        .user_and_password("fixture".into(), password)
        .connect(endpoint)
        .await
        .map_err(|_| "fixture NATS connection failed")?;
    let js = async_nats::jetstream::new(client);
    let name = format!("SYNCWAVE_FIXTURE_RESTART_{id}");
    let subject = format!("syncwave.fixture.restart.{id}");
    if phase == "prepare" {
        let stream = js
            .create_stream(async_nats::jetstream::stream::Config {
                name: name.clone(),
                subjects: vec![subject.clone()],
                storage: async_nats::jetstream::stream::StorageType::File,
                max_messages: 100,
                max_bytes: 1048576,
                ..Default::default()
            })
            .await
            .map_err(|_| "fixture stream creation failed (use a new id)")?;
        for number in 0..20 {
            let ack = js
                .publish(subject.clone(), format!("retained-{number}").into())
                .await
                .map_err(|_| "publish failed")?
                .await
                .map_err(|_| "PubAck failed")?;
            if ack.sequence != number + 1 {
                return Err("unexpected sequence".into());
            }
        }
        stream
            .create_consumer(async_nats::jetstream::consumer::pull::Config {
                durable_name: Some("restart_durable".into()),
                max_ack_pending: 20,
                ack_policy: async_nats::jetstream::consumer::AckPolicy::Explicit,
                ..Default::default()
            })
            .await
            .map_err(|_| "durable creation failed")?;
        println!(
            "prepared: 20 file-backed messages and durable consumer; restart NOT yet verified"
        );
    } else if phase == "resume" {
        let stream = js
            .get_stream(name.clone())
            .await
            .map_err(|_| "retained stream missing")?;
        let consumer: async_nats::jetstream::consumer::PullConsumer = stream
            .get_consumer("restart_durable")
            .await
            .map_err(|_| "retained durable missing")?;
        let mut messages = consumer
            .fetch()
            .max_messages(20)
            .expires(Duration::from_secs(2))
            .messages()
            .await
            .map_err(|_| "fetch failed")?;
        let mut count = 0;
        while let Some(message) = messages.next().await {
            let message = message.map_err(|_| "retained message failed")?;
            if message.payload.as_ref() != format!("retained-{count}").as_bytes() {
                return Err("retained payload mismatch".into());
            }
            message
                .double_ack()
                .await
                .map_err(|_| "durable ack failed")?;
            count += 1;
        }
        if count != 20 {
            return Err("retained message count mismatch".into());
        }
        js.delete_stream(name)
            .await
            .map_err(|_| "own fixture cleanup failed")?;
        println!("resumed: 20 retained messages consumed and acknowledged; own fixture removed");
    } else {
        return Err("phase must be prepare or resume".into());
    }
    Ok(())
}
