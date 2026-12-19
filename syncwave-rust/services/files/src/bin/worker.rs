#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("files-worker: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_files::worker::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("files-worker: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
