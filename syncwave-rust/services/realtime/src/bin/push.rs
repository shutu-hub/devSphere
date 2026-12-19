#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("realtime-push: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_realtime::serve_push().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("realtime-push: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
