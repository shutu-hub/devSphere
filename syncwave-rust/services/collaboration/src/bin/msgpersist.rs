#[tokio::main]
async fn main() -> std::process::ExitCode {
    if let Err(error) = syncwave_platform::telemetry::init() {
        eprintln!("collaboration-msgpersist: {error}");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_collaboration::message_persist::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-msgpersist: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
