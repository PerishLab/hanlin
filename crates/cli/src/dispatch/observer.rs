use crate::action::{Materials, Work};
use crate::command::Command;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{OBSERVER, SCOPE, SCOUT};

pub fn guard(command: Option<&Command>) -> Outcome<()> {
    if let Some(binding) = std::env::var_os(SCOUT) {
        return scout(command, &binding);
    }
    let Some(binding) = std::env::var_os(SCOPE) else {
        return Ok(());
    };
    match command {
        None
        | Some(
            Command::Inbox { .. }
            | Command::Read { .. }
            | Command::Status { .. }
            | Command::Material {
                action: Materials::List { .. } | Materials::Read { .. },
            },
        ) => Ok(()),
        Some(Command::Post {
            author,
            binding: Some(id),
            reply: false,
            ..
        }) if author == OBSERVER && binding == id.to_string().as_str() => Ok(()),
        _ => Err(Fault::new(
            Class::Policy,
            "observer may only read or post its reminder",
        )),
    }
}

fn scout(command: Option<&Command>, binding: &std::ffi::OsStr) -> Outcome<()> {
    match command {
        None
        | Some(
            Command::Inbox { ack: false, .. }
            | Command::Read { .. }
            | Command::Status { .. }
            | Command::Material {
                action: Materials::List { .. } | Materials::Read { .. },
            },
        ) => Ok(()),
        Some(Command::Obligation {
            action:
                Work::Submit {
                    binding: id,
                    post: None,
                    ..
                },
        }) if binding == id.to_string().as_str() => Ok(()),
        _ => Err(Fault::new(
            Class::Policy,
            "scout may only read or submit evidence for its own binding",
        )),
    }
}
