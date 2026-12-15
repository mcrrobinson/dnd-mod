//! Work that needs `&mut dyn ClientHost` (sending a payload, opening a screen) queued from hooks
//! that only get `&dyn ClientHost` (screens, HUD) or from payload handlers; run at the next
//! client tick, in order.

use std::sync::Mutex;

use mod_api::ClientHost;

type Job = Box<dyn FnOnce(&mut dyn ClientHost) + Send>;

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

pub fn queue(job: impl FnOnce(&mut dyn ClientHost) + Send + 'static) {
    JOBS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Box::new(job));
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let jobs = std::mem::take(&mut *JOBS.lock().unwrap_or_else(|e| e.into_inner()));
    for job in jobs {
        job(host);
    }
}
