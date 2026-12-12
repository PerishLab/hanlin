use crate::action::Materials;
use crate::command::Command;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{OBSERVER, SCOPE};

pub fn guard(command: Option<&Command>) -> Outcome<()> {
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
