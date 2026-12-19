#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-search-worker: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::message_search::run_worker().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-search-worker: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
