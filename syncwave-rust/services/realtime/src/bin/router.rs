#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("realtime-router: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_realtime::serve_router().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("realtime-router: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
