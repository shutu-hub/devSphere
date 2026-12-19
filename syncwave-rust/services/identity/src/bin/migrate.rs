#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_identity::migrate().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("identity-migrate: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
