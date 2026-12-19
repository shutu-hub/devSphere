#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-outbox: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::outbox::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-outbox: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
