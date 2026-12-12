use super::Dispatcher;
use crate::action::{Edit, Materials};
use hanlin::adaptor::caller::standalone;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::material::Edition;
use std::io;

impl Dispatcher {
    pub(super) fn material(&self, action: Materials) -> Outcome<String> {
        match action {
            Materials::List { formation } => self.query(|s| s.materials(&formation)),
            Materials::Read {
                formation,
                reference,
            } => self.query(|s| s.material(&formation, &reference)),
            Materials::Create(edit) => self.revise(edit, None),
            Materials::Update { edit, base } => self.revise(edit, Some(base)),
        }
    }

    fn revise(&self, edit: Edit, base: Option<u64>) -> Outcome<String> {
        if edit.binding.is_none() && standalone().is_err() {
            return Err(Fault::new(
                Class::Policy,
                "seat material writes require a binding",
            ));
        }
        let body = match edit.body {
            Some(text) => text,
            None => io::read_to_string(io::stdin().lock())
                .map_err(|err| Fault::new(Class::Input, format!("read material body: {err}")))?,
        };
        self.mutate(|s| {
            s.revise(Edition {
                formation: edit.formation,
                author: edit.author,
                binding: edit.binding,
                name: edit.name,
                base,
                body,
            })
        })
    }
}
