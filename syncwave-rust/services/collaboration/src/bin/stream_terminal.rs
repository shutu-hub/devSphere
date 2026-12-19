#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-stream-terminal: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::message_stream_terminal::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-stream-terminal: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
