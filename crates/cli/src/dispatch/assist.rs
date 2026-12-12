use super::Dispatcher;
use hanlin::adaptor::caller::standalone;
use hanlin::error::{Class, Fault, Outcome};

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
