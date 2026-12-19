#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("files-server: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_files::serve().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("files-server: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
