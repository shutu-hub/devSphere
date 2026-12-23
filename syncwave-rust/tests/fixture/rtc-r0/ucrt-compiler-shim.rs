use std::{
    env,
    path::PathBuf,
    process::{self, Command},
};

fn main() {
    let compiler = env::current_exe().expect("resolve compiler shim");
    let compiler = compiler.file_name().expect("compiler executable name");
    let ucrt = PathBuf::from(env::var_os("SYNCWAVE_R0_UCRT_BIN").expect("SYNCWAVE_R0_UCRT_BIN"));
    let inherited_path = env::var_os("PATH").unwrap_or_default();
    let compiler_path =
        env::join_paths(std::iter::once(ucrt.clone()).chain(env::split_paths(&inherited_path)))
            .expect("construct compiler DLL search path");
    let result = Command::new(ucrt.join(compiler))
        .args(env::args_os().skip(1))
        .env("PATH", compiler_path)
        .status()
        .expect("start the real UCRT compiler");
    process::exit(result.code().unwrap_or(1));
}
