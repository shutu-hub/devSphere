#[tokio::main]
async fn main() -> std::process::ExitCode {
    match syncwave_files::migrate().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("files-migrate: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
