use crate::process::{Boot, binary, log, resolve, spawn, validcwd, validtpl};
use hanlin::board::{Draft, targets};
use hanlin::engine::Profile;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::material;
use hanlin::model::{Activity, Binding, Lifecycle, Post, Seat, State, Status, Tier};
use hanlin::store::Store;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub struct Notice {
    pub draft: Draft,
    pub cwd: Option<PathBuf>,
    pub template: Option<String>,
    pub tier: Option<Tier>,
    pub idle: u64,
}

struct Fallback<'a> {
    cwd: Option<&'a Path>,
    template: Option<&'a str>,
    tier: Option<Tier>,
}

struct Router<'a> {
    store: &'a mut Store,
    home: &'a Path,
    fb: Fallback<'a>,
}

pub fn publish(home: &Path, spec: Notice) -> Outcome<Post> {
    material::preflight(home, &spec.draft.formation, &spec.draft.body)?;
    let dir = spec.cwd.as_deref().map(resolve).transpose()?;
    if let Some(ref path) = dir {
        validcwd(path)?;
    }
    if !spec.draft.reply {
        if let Some(ref tpl) = spec.template {
            let level = spec.tier.unwrap_or(Tier::Standard);
            Store::query(home, |s| validtpl(s, tpl, level))?;
        }
        return Store::mutate(home, |s| s.publish(spec.draft));
    }
    let exe = binary()?;
    let mut wake: Option<(Boot, Stdio)> = None;
    let post = Store::mutate(home, |s| {
        s.collaboration(&spec.draft.formation, &spec.draft.body)?;
        let mut router = Router {
            store: s,
            home,
            fb: Fallback {
                cwd: dir.as_deref(),
                template: spec.template.as_deref(),
                tier: spec.tier,
            },
        };
        if let Some(found) = router.existing(&spec.draft.formation, &spec.draft.key) {
            wake = router.replay(&spec.draft, spec.idle)?;
            return Ok(found);
        }
        wake = router.prepare(&spec.draft, spec.idle)?;
        router.store.publish(spec.draft)
    })?;
    if let Some((boot, log)) = wake {
        spawn(home, &boot, &exe, log)?;
    }
    Ok(post)
}

impl Router<'_> {
    fn existing(&self, formation: &str, key: &str) -> Option<Post> {
        self.store
            .ledger()
            .posts
            .iter()
            .find(|p| p.formation == formation && p.key == key)
            .cloned()
    }

    fn replay(&self, draft: &Draft, idle: u64) -> Outcome<Option<(Boot, Stdio)>> {
        let Some(triple) = self.recovery(&draft.formation, &draft.mentions) else {
            return Ok(None);
        };
        self.boot(draft.formation.clone(), triple, idle).map(Some)
    }

    fn recovery(&self, formation: &str, mentions: &[String]) -> Option<(PathBuf, String, Tier)> {
        let form = self.store.ledger().formations.get(formation)?;
        for seat in targets(mentions) {
            let slot = form.seats.get(&seat)?;
            let pending = self.pending(formation, &seat);
            let running = active(slot).is_some_and(|b| b.activity == Activity::Running);
            if pending && !running {
                let triple = self.fb.resolve(slot);
                if triple.is_some() {
                    return triple;
                }
            }
        }
        None
    }

    fn prepare(&mut self, draft: &Draft, idle: u64) -> Outcome<Option<(Boot, Stdio)>> {
        if draft.key.trim().is_empty() || draft.body.trim().is_empty() {
            return Err(Fault::new(Class::Input, "post key and body required"));
        }
        if let Some(bid) = draft.binding {
            self.store.verify(&draft.formation, &draft.author, bid)?;
        }
        let list = targets(&draft.mentions);
        if list.is_empty() {
            return Err(Fault::new(
                Class::Input,
                "reply requires at least one seat mention",
            ));
        }
        self.validate(&draft.formation)?;
        let mut launch = None;
        for seat in list {
            if let Some(triple) = self.provision(&draft.formation, &seat)?
                && launch.is_none()
            {
                launch = Some(triple);
            }
        }
        launch
            .map(|triple| self.boot(draft.formation.clone(), triple, idle))
            .transpose()
    }

    fn boot(
        &self,
        formation: String,
        triple: (PathBuf, String, Tier),
        idle: u64,
    ) -> Outcome<(Boot, Stdio)> {
        let (cwd, template, tier) = triple;
        let log = log(self.home, &formation)?;
        Ok((
            Boot {
                formation,
                cwd,
                template,
                tier,
                idle,
            },
            log,
        ))
    }

    fn validate(&self, formation: &str) -> Outcome<()> {
        let form = self
            .store
            .ledger()
            .formations
            .get(formation)
            .ok_or_else(|| Fault::new(Class::Missing, "unknown formation"))?;
        if form.status == Status::Closed {
            return Err(Fault::new(
                Class::Policy,
                format!("formation is closed: {formation}"),
            ));
        }
        Ok(())
    }

    fn provision(
        &mut self,
        formation: &str,
        seat: &str,
    ) -> Outcome<Option<(PathBuf, String, Tier)>> {
        let slot = self
            .store
            .ledger()
            .formations
            .get(formation)
            .and_then(|f| f.seats.get(seat))
            .ok_or_else(|| Fault::new(Class::Missing, format!("unknown seat: {seat}")))?;
        let holder = active(slot);
        if slot.current.is_some() && holder.is_none_or(|b| b.lifecycle != Lifecycle::Active) {
            return Err(Fault::new(
                Class::Conflict,
                format!("seat {seat} binding is not active"),
            ));
        }
        let tier = self.fb.level(slot, holder);
        if let Some(tpl) = self.fb.template {
            validtpl(self.store, tpl, tier)?;
        }
        if self.fb.tier.is_some()
            && let Some(ref tpl) = self.fb.tpl(slot, holder)
        {
            validtpl(self.store, tpl, tier)?;
        }
        if holder.is_some_and(|b| b.activity == Activity::Running) {
            return Ok(None);
        }
        let triple = self.fb.resolve(slot);
        let Some((ref cwd, ref tpl, tier)) = triple else {
            return Err(Fault::new(
                Class::Input,
                format!("seat {seat} requires --cwd and --template"),
            ));
        };
        validcwd(cwd)?;
        validtpl(self.store, tpl, tier)?;
        self.store.seed(Profile {
            formation,
            seat,
            template: tpl,
            tier: Some(tier),
            cwd,
        })?;
        Ok(triple)
    }

    fn pending(&self, formation: &str, seat: &str) -> bool {
        self.store
            .ledger()
            .obligations
            .values()
            .any(|o| o.formation == formation && o.seat == seat && o.state == State::Pending)
    }
}

impl Fallback<'_> {
    fn level(&self, slot: &Seat, holder: Option<&Binding>) -> Tier {
        self.tier
            .or(slot.tier)
            .or_else(|| holder.map(|b| b.snapshot.tier))
            .unwrap_or(Tier::Standard)
    }

    fn tpl(&self, slot: &Seat, holder: Option<&Binding>) -> Option<String> {
        slot.template
            .clone()
            .or_else(|| holder.map(|b| b.snapshot.template.clone()))
            .or_else(|| self.template.map(str::to_owned))
    }

    fn resolve(&self, slot: &Seat) -> Option<(PathBuf, String, Tier)> {
        let holder = active(slot);
        let cwd = slot
            .cwd
            .clone()
            .or_else(|| holder.and_then(|b| b.snapshot.cwd.clone()))
            .or_else(|| self.cwd.map(Path::to_path_buf))?;
        let tpl = self.tpl(slot, holder)?;
        Some((cwd, tpl, self.level(slot, holder)))
    }
}

fn active(slot: &Seat) -> Option<&Binding> {
    slot.current
        .and_then(|id| slot.history.iter().find(|b| b.id == id))
}
