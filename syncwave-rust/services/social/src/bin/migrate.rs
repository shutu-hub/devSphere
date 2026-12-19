#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_social::migrate().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("social-migrate: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
