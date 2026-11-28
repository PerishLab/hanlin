use crate::process::{Boot, binary, resolve, spawnserve, stderrlog, validcwd, validtpl};
use hanlin::board::{Draft, targets};
use hanlin::error::{Class, Fault, Outcome};
use hanlin::model::{Activity, Binding, Lifecycle, Post, Seat, State, Status};
use hanlin::store::Store;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub struct Notice {
    pub draft: Draft,
    pub cwd: Option<PathBuf>,
    pub template: Option<String>,
    pub idle: u64,
}

struct Fallback<'a> {
    cwd: Option<&'a Path>,
    template: Option<&'a str>,
}

struct Router<'a> {
    store: &'a mut Store,
    home: &'a Path,
    fb: Fallback<'a>,
}

pub fn publish(home: &Path, spec: Notice) -> Outcome<Post> {
    let dir = spec.cwd.as_deref().map(resolve).transpose()?;
    if let Some(ref path) = dir {
        validcwd(path)?;
    }
    if !spec.draft.reply {
        if let Some(ref tpl) = spec.template {
            Store::query(home, |s| validtpl(s, tpl))?;
        }
        return Store::mutate(home, |s| s.publish(spec.draft));
    }
    let exe = binary()?;
    let mut wake: Option<(Boot, Stdio)> = None;
    let post = Store::mutate(home, |s| {
        if let Some(ref tpl) = spec.template {
            validtpl(s, tpl)?;
        }
        let mut router = Router {
            store: s,
            home,
            fb: Fallback {
                cwd: dir.as_deref(),
                template: spec.template.as_deref(),
            },
        };
        if let Some(found) = router.existing(&spec.draft.formation, &spec.draft.key) {
            wake = router.replaywake(&spec.draft, spec.idle)?;
            return Ok(found);
        }
        wake = router.prepare(&spec.draft, spec.idle)?;
        router.store.publish(spec.draft)
    })?;
    if let Some((boot, log)) = wake {
        spawnserve(home, &boot, &exe, log)?;
    }
    Ok(post)
}

impl Router<'_> {
    fn existing(&self, formation: &str, key: &str) -> Option<Post> {
        self.store
            .ledger
            .posts
            .iter()
            .find(|p| p.formation == formation && p.key == key)
            .cloned()
    }

    fn replaywake(&self, draft: &Draft, idle: u64) -> Outcome<Option<(Boot, Stdio)>> {
        let Some((cwd, tpl)) = self.pendingboot(&draft.formation, &draft.mentions) else {
            return Ok(None);
        };
        self.boot(draft.formation.clone(), cwd, tpl, idle).map(Some)
    }

    fn pendingboot(&self, formation: &str, mentions: &[String]) -> Option<(PathBuf, String)> {
        let form = self.store.ledger.formations.get(formation)?;
        for seat in targets(mentions) {
            let slot = form.seats.get(&seat)?;
            let pending = self.haspending(formation, &seat);
            let running = active(slot).is_some_and(|b| b.activity == Activity::Running);
            if pending && !running {
                let pair = resolvepair(slot, &self.fb);
                if pair.is_some() {
                    return pair;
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
        self.checkform(&draft.formation)?;
        let mut launch = None;
        for seat in list {
            if let Some(pair) = self.prepareseat(&draft.formation, &seat)?
                && launch.is_none()
            {
                launch = Some(pair);
            }
        }
        launch
            .map(|(cwd, tpl)| self.boot(draft.formation.clone(), cwd, tpl, idle))
            .transpose()
    }

    fn boot(
        &self,
        formation: String,
        cwd: PathBuf,
        tpl: String,
        idle: u64,
    ) -> Outcome<(Boot, Stdio)> {
        let log = stderrlog(self.home, &formation)?;
        Ok((
            Boot {
                formation,
                cwd,
                template: tpl,
                idle,
            },
            log,
        ))
    }

    fn checkform(&self, formation: &str) -> Outcome<()> {
        let form = self
            .store
            .ledger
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

    fn prepareseat(&mut self, formation: &str, seat: &str) -> Outcome<Option<(PathBuf, String)>> {
        let slot = self
            .store
            .ledger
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
        if holder.is_some_and(|b| b.activity == Activity::Running) {
            return Ok(None);
        }
        let pair = resolvepair(slot, &self.fb);
        let Some((ref cwd, ref tpl)) = pair else {
            return Err(Fault::new(
                Class::Input,
                format!("seat {seat} requires --cwd and --template"),
            ));
        };
        validcwd(cwd)?;
        validtpl(self.store, tpl)?;
        self.saveprofile(formation, seat, (cwd, tpl));
        Ok(pair)
    }

    fn saveprofile(&mut self, formation: &str, seat: &str, pair: (&Path, &str)) {
        if let Some(form) = self.store.ledger.formations.get_mut(formation)
            && let Some(slot) = form.seats.get_mut(seat)
        {
            if slot.cwd.is_none() {
                slot.cwd = Some(pair.0.to_path_buf());
            }
            if slot.template.is_none() {
                slot.template = Some(pair.1.to_owned());
            }
        }
    }

    fn haspending(&self, formation: &str, seat: &str) -> bool {
        self.store
            .ledger
            .obligations
            .values()
            .any(|o| o.formation == formation && o.seat == seat && o.state == State::Pending)
    }
}

fn resolvepair(slot: &Seat, fb: &Fallback<'_>) -> Option<(PathBuf, String)> {
    let holder = active(slot);
    let cwd = slot
        .cwd
        .clone()
        .or_else(|| holder.and_then(|b| b.snapshot.cwd.clone()))
        .or_else(|| fb.cwd.map(Path::to_path_buf))?;
    let tpl = slot
        .template
        .clone()
        .or_else(|| holder.map(|b| b.snapshot.template.clone()))
        .or_else(|| fb.template.map(str::to_owned))?;
    Some((cwd, tpl))
}

fn active(slot: &Seat) -> Option<&Binding> {
    slot.current
        .and_then(|id| slot.history.iter().find(|b| b.id == id))
}
