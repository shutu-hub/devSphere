#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-msgtransfer: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::message_transfer::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-msgtransfer: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
