#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: files-sticker-catalog publish <directory> | withdraw <slug>");
        return std::process::ExitCode::FAILURE;
    }
    match syncwave_files::manage_sticker_catalog(&args[0], &args[1]).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("files-sticker-catalog: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
