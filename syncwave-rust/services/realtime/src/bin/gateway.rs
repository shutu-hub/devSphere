#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("realtime: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_realtime::serve_gateway().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("realtime: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
