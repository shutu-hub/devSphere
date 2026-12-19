#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_collaboration::migrate().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("collaboration-migrate: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
