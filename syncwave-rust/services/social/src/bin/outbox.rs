#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("social-outbox: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_social::outbox::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("social-outbox: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
