use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let code = unitwatch_cli::run_standalone(&args, env!("CARGO_PKG_VERSION"));
    ExitCode::from(code)
}
