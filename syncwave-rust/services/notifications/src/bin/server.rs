#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("notifications-server: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_notifications::serve().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("notifications-server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
