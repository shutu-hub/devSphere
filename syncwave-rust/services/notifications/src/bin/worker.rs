#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("notifications-worker: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_notifications::worker::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("notifications-worker: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
