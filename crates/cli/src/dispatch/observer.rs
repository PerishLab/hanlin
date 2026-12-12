use crate::action::{Decisions, Materials, Team, Work};
use crate::command::Command;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{SCOPE, SCOUT};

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
            Command::Inbox { ack: false, .. }
            | Command::Read { .. }
            | Command::Status { .. }
            | Command::Formation {
                action: Team::Evidence { .. },
            }
            | Command::Material {
                action:
                    Materials::List { .. }
                    | Materials::Read { .. }
                    | Materials::Decision {
                        action: Decisions::Show { .. },
                    },
            },
        ) => Ok(()),
        Some(Command::Formation {
            action: Team::Findings { binding: id, .. },
        }) if binding == id.to_string().as_str() => Ok(()),
        _ => Err(Fault::new(
            Class::Policy,
            "observer may only read or return its close review report",
        )),
    }
}

pub(super) fn scope() -> Outcome<Option<u64>> {
    std::env::var_os(SCOPE)
        .map(|raw| {
            raw.to_str()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| Fault::new(Class::Policy, "invalid observer scope"))
        })
        .transpose()
}

fn scout(command: Option<&Command>, binding: &std::ffi::OsStr) -> Outcome<()> {
    match command {
        None
        | Some(
            Command::Inbox { ack: false, .. }
            | Command::Read { .. }
            | Command::Status { .. }
            | Command::Material {
                action:
                    Materials::List { .. }
                    | Materials::Read { .. }
                    | Materials::Decision {
                        action: Decisions::Show { .. },
                    },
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
