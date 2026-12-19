#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_notifications::ops::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("notifications-ops: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
