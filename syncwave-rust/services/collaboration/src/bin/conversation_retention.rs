#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-conversation-retention: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::conversation_retention::run_worker().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-conversation-retention: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
