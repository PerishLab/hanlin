pub mod config;
mod http;
pub mod meter;
mod sse;
mod stream;

use super::Fence;
use super::trace::{Evidence, Trace};
use super::{Boot, Event};
use crate::error::{Class, Fault, Outcome};
use crate::model::{Delivery, SCOPE, Vendor};
use http::Client;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

struct Prompt {
    text: String,
    before: Option<Fence>,
}

pub struct Santi {
    pub strand: String,
    pub confirmed: Option<String>,
    cwd: Option<PathBuf>,
    primer: Option<String>,
    cmd: Option<Sender<Prompt>>,
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    turn: Arc<Mutex<Option<String>>>,
    client: Client,
    active: usize,
    trace: Trace,
}

impl Santi {
    pub fn connect(boot: Boot, depth: &'static str) -> Outcome<Self> {
        let cfg = config::resolve(&boot.cwd, &boot.env);
        let client = Client::new(cfg);
        let (strand, confirmed) = client.open(&boot)?;
        client.environ(&strand, &boot.cwd, &boot.env, depth)?;
        let (ctx, crx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let turn = Arc::new(Mutex::new(None));
        let worker = stream::Worker {
            client: client.clone(),
            strand: strand.clone(),
            out: etx,
            stop: Arc::clone(&stop),
            turn: Arc::clone(&turn),
        };
        thread::spawn(move || worker.run(crx));
        let primer = (!boot.primer.trim().is_empty()).then_some(boot.primer);
        Ok(Self {
            strand,
            confirmed,
            cwd: (!boot.env.contains_key(SCOPE)).then_some(boot.cwd),
            primer,
            cmd: Some(ctx),
            rx: erx,
            stop,
            turn,
            client,
            active: 0,
            trace: Trace::default(),
        })
    }

    pub fn busy(&self) -> bool {
        self.active > 0
    }

    pub fn send(&mut self, text: &str) -> Outcome<Delivery> {
        self.queue(text, None)
    }

    pub(super) fn queue(&mut self, text: &str, before: Option<Fence>) -> Outcome<Delivery> {
        let Some(tx) = self.cmd.as_ref() else {
            return Err(Fault::new(Class::State, "santi session closed"));
        };
        let prompt = self.cwd.as_deref().map_or_else(
            || text.to_owned(),
            |cwd| anchor(cwd, self.primer.take().as_deref(), text),
        );
        tx.send(Prompt {
            text: prompt,
            before,
        })
        .map_err(|_| Fault::new(Class::State, "santi worker thread exited"))?;
        self.active = self.active.saturating_add(1);
        self.trace.begin();
        Ok(Delivery::Queued)
    }

    pub fn poll(&mut self) -> Option<Event> {
        let ev = self.rx.try_recv().ok()?;
        match &ev {
            Event::Completed(_) => {
                self.active = self.active.saturating_sub(1);
            }
            Event::Unknown(_)
            | Event::Failed(_)
            | Event::Limited(_)
            | Event::Exhausted(..)
            | Event::Auth(_)
            | Event::Closed => {
                self.active = 0;
            }
            Event::Accepted(_) | Event::Started(_) => {}
        }
        Some(ev)
    }

    pub fn evidence(&mut self) -> Evidence {
        self.trace.evidence(Vendor::Santi, &self.strand, None, None)
    }

    pub fn shutdown(&mut self) {
        if self.cmd.take().is_none() {
            return;
        }
        let mut turn = self.turn.lock().unwrap_or_else(|err| err.into_inner());
        self.stop.store(true, Ordering::Release);
        if self.busy() {
            *turn = self.client.interrupt(&self.strand, turn.take());
            self.active = 0;
        }
    }
}

fn anchor(cwd: &Path, primer: Option<&str>, text: &str) -> String {
    let dir = cwd.display();
    let mut parts = vec![format!(
        "Assigned repository worktree: `{dir}`.\nChange into `{dir}` (`cd \"{dir}\"` / `Set-Location \"{dir}\"`, or pass `-C \"{dir}\"` on git commands) before running shell commands, and never modify files outside `{dir}`."
    )];
    if let Some(guide) = primer.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(guide.to_owned());
    }
    parts.push(text.to_owned());
    parts.join("\n\n")
}
