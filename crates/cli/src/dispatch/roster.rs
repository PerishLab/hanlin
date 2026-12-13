use super::Dispatcher;
use crate::action::Roster;
use crate::parse::{level, pair, runtime};
use crate::process::{resolve, validcwd};
use hanlin::adaptor::caller::standalone;
use hanlin::engine::Request;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::receipt;
use hanlin::store::Store;

impl Dispatcher {
    pub(super) fn roster(&self, action: Roster) -> Outcome<String> {
        match action {
            Roster::Verify {
                formation,
                seat,
                verification,
            } => {
                let show = |s: &Store| {
                    s.inspect(&formation)?
                        .seats
                        .into_iter()
                        .find(|slot| slot.seat == seat)
                        .ok_or_else(|| Fault::new(Class::Missing, "unknown seat"))
                };
                if let Some(change) = verification.change() {
                    standalone()?;
                    self.mutate(|s| {
                        s.supervise(&formation, &seat, change)?;
                        show(s)
                    })
                } else {
                    self.query(show)
                }
            }
            Roster::Bind {
                formation,
                seat,
                worker,
                role,
                template,
                tier,
                vendor,
                pin,
                entry,
                confirmed,
                session,
                cwd,
                distinct,
            } => {
                standalone()?;
                let cwd = cwd.as_deref().map(resolve).transpose()?;
                if let Some(path) = &cwd {
                    validcwd(path)?;
                }
                let req = Request {
                    formation,
                    seat,
                    worker,
                    role,
                    template,
                    tier: Some(level(tier)),
                    pin: pin.as_deref().map(pair).transpose()?,
                    entry,
                    confirmed,
                    session,
                    cwd,
                    distinct,
                };
                let vendor = vendor.map(runtime);
                self.mutate(|s| receipt::binding(&s.enlist(req, vendor)?))
            }
            Roster::Release {
                formation,
                seat,
                binding,
            } => self.mutate(|s| receipt::binding(&s.release(&formation, &seat, binding)?)),
            Roster::Stale {
                formation,
                seat,
                binding,
            } => self.mutate(|s| receipt::binding(&s.stale(&formation, &seat, binding)?)),
            Roster::Revoke { formation, seat } => self.mutate(|s| {
                s.revoke(&formation, &seat)?
                    .as_ref()
                    .map(receipt::binding)
                    .transpose()
            }),
        }
    }
}
