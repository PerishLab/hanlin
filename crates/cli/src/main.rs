mod command;
mod dispatch;
mod launch;
mod parse;

use clap::Parser;
use command::Cli;
use dispatch::execute;
use std::process;

fn main() {
    if let Err(error) = plumb::identity!("HANLIN") {
        eprintln!("{error}");
        process::exit(1);
    }
    let cli = Cli::parse();
    match execute(cli) {
        Ok(output) => println!("{output}"),
        Err(fault) => {
            eprintln!("{fault}");
            process::exit(1);
        }
    }
}
