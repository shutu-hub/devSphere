#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    if let Err(error) = win::run() {
        eprintln!("dictation-native: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    std::process::exit(1);
}
