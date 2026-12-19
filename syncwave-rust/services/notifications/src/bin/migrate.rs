#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_notifications::migrate().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("notifications-migrate: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
