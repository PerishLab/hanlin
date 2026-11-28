use std::process;

use clap::Parser;

#[derive(Parser)]
#[command(
    name = "hanlin",
    version = version(),
    about = "Harness-agnostic specialist seat and live-session coordination control plane."
)]
struct Cli {}

fn version() -> &'static str {
    plumb::version!("HANLIN")
}

fn main() {
    if let Err(error) = plumb::identity!("HANLIN") {
        eprintln!("{error}");
        process::exit(1);
    }
    let _ = Cli::parse();
    println!("{}", hanlin::name());
}
