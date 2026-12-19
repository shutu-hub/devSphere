#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::serve().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
