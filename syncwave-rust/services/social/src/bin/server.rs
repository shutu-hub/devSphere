#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("social-server: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_social::serve().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("social-server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
