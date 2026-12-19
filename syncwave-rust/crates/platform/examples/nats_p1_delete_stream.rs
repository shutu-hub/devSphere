use std::{env, time::Duration};

fn required(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    env::var(name).map_err(|_| format!("missing {name}").into())
}

/// Destructive S4/S7 fixture used only by controlled failure-injection tests.
/// It deletes one named JetStream stream with the setup credential.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = required("SYNCWAVE_NATS_URL")?;
    let password = required("NATS_SETUP_PASSWORD")?;
    let setup_user = env::var("SYNCWAVE_NATS_SETUP_USER").unwrap_or_else(|_| "setup".into());
    let stream_name = env::args().nth(1).ok_or("missing stream name argument")?;
    let client = async_nats::ConnectOptions::new()
        .user_and_password(setup_user, password)
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&url)
        .await
        .map_err(|_| "setup NATS connection failed")?;
    let js = async_nats::jetstream::new(client);
    js.delete_stream(&stream_name)
        .await
        .map_err(|_| "stream delete failed")?;
    println!("deleted stream {stream_name}");
    Ok(())
}
