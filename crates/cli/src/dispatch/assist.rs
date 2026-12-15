use super::Dispatcher;
use crate::action::{Decisions, Materials, Work};
use crate::command::Command;
use hanlin::adaptor::caller::standalone;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::SCOUT;

pub fn guard(command: Option<&Command>) -> Outcome<()> {
    let Some(binding) = std::env::var_os(SCOUT) else {
        return Ok(());
    };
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

impl Dispatcher {
    pub(super) fn assist(
        &self,
        id: String,
        enable: bool,
        disable: bool,
        adopt: Option<String>,
    ) -> Outcome<String> {
        standalone()?;
        let mode = match (enable, disable, adopt) {
            (true, false, None) => true,
            (false, true, None) => false,
            (false, false, Some(seat)) => {
                return self.mutate(|s| {
                    s.adopt(&id, &seat)?;
                    s.inspect(&id)
                });
            }
            _ => {
                return Err(Fault::new(
                    Class::Input,
                    "choose one of --enable, --disable, or --takeover",
                ));
            }
        };
        self.mutate(|s| {
            s.permit(&id, mode)?;
            s.inspect(&id)
        })
    }
}
