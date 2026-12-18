use std::sync::{Condvar, Mutex};

static SLOTS: Mutex<usize> = Mutex::new(4);
static READY: Condvar = Condvar::new();

struct Permit;

impl Permit {
    fn acquire() -> Self {
        let slots = SLOTS.lock().expect("test slots");
        let mut available = READY
            .wait_while(slots, |count| *count == 0)
            .expect("process capacity");
        *available -= 1;
        Self
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        *SLOTS.lock().expect("test slots") += 1;
        READY.notify_one();
    }
}

thread_local! {
    static TEST: Permit = Permit::acquire();
}

pub(crate) fn reserve() {
    TEST.with(|_| ());
}
