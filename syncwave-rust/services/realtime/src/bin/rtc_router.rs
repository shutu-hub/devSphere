#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("realtime-rtc-router: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_realtime::serve_rtc_router().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("realtime-rtc-router: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
