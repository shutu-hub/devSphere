#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("identity: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_identity::serve().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("identity: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
