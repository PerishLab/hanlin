mod action;
mod command;
mod dispatch;
mod launch;
mod mount;
mod parse;
mod post;
mod process;
mod setup;

use clap::Parser;
use command::Cli;
use dispatch::execute;
use std::process::exit;

fn main() {
    if let Err(error) = plumb::identity!("HANLIN") {
        eprintln!("{error}");
        exit(1);
    }
    let cli = Cli::parse();
    match execute(cli) {
        Ok(output) => println!("{output}"),
        Err(fault) => {
            eprintln!("{fault}");
            exit(1);
        }
    }
}
