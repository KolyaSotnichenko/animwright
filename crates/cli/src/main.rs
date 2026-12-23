use std::process::ExitCode;

fn main() -> ExitCode {
    animwright_cli::commands::main(std::env::args().skip(1).collect())
}
