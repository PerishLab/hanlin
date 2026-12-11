mod action;
mod command;
mod dispatch;
mod launch;
mod mount;
mod parse;
mod post;
mod process;
mod skill;
mod usage;

use clap::Parser;
use command::{Cli, Command};
use dispatch::execute;
use std::process::exit;

fn main() {
    if let Err(error) = plumb::identity!("HANLIN") {
        eprintln!("{error}");
        exit(1);
    }
    let cli = Cli::parse();
    if let Err(error) = dispatch::guard(cli.command.as_ref()) {
        eprintln!("{error}");
        exit(1);
    }
    if let Cli {
        home,
        command: Some(Command::Skill { action }),
        ..
    } = cli
    {
        exit(skill::run(home, action));
    }
    match execute(cli) {
        Ok(output) => println!("{output}"),
        Err(fault) => {
            eprintln!("{fault}");
            exit(1);
        }
    }
}
