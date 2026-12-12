mod boundary;
mod contrast;
mod cycle;
mod fixture;
mod handoff;
mod parent;
mod reassign;
mod setup;

use setup::{Env, hold};

use serde_json::Value;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

fn binding(view: &Value, seat: &str) -> u64 {
    view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|slot| slot["seat"] == seat)
        .unwrap_or_else(|| panic!("{seat}"))["active"]["id"]
        .as_u64()
        .expect("id")
}

fn pending(view: &Value, seat: &str) -> u64 {
    view["waiting"]
        .as_array()
        .expect("waiting")
        .iter()
        .find(|ob| ob["seat"] == seat && ob["state"] == "pending")
        .unwrap_or_else(|| panic!("{seat}"))["id"]
        .as_u64()
        .expect("id")
}

struct Order<'a> {
    form: &'a str,
    parent: u64,
    seat: &'a str,
    summary: &'a str,
}

fn scout(env: &Env, order: Order<'_>) -> Vec<String> {
    let cwd = env.work.to_str().expect("utf8");
    words(&[
        "commission",
        "--assist",
        "--binding",
        &order.parent.to_string(),
        "--tier",
        "light",
        "--formation",
        order.form,
        "--goal",
        "ship",
        "--cwd",
        cwd,
        "--template",
        "solo",
        "--summary",
        order.summary,
        "--seat",
        order.seat,
        "--caller",
        "none",
        "--no-origin",
    ])
}

fn submit(ob: u64, binding: u64, artifact: &str) -> Vec<String> {
    words(&[
        "obligation",
        "submit",
        "--obligation",
        &ob.to_string(),
        "--binding",
        &binding.to_string(),
        "--artifact",
        artifact,
    ])
}

fn active<'a>(view: &'a Value, seat: &str) -> &'a Value {
    &view["seats"]
        .as_array()
        .expect("seats")
        .iter()
        .find(|slot| slot["seat"] == seat)
        .unwrap_or_else(|| panic!("{seat}"))["active"]
}

struct Proc(Option<Child>);

impl Proc {
    fn running(&mut self) -> bool {
        self.0.as_mut().unwrap().try_wait().unwrap().is_none()
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn until(mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if pred() {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
    panic!("timeout");
}
