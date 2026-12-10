//! Offline mode: while it is on, Europium makes no connections of its own.
//!
//! Everything that loads from the web asks here first.

use std::sync::atomic::{AtomicBool, Ordering};

static OFFLINE: AtomicBool = AtomicBool::new(false);

/// What a load that offline mode stopped says.
pub const STOPPED: &str = "Offline mode is on.";

pub fn offline() -> bool {
    OFFLINE.load(Ordering::Relaxed)
}

pub fn set_offline(on: bool) {
    OFFLINE.store(on, Ordering::Relaxed);
}

/// `Ok` when connections may be made.
pub fn allowed() -> Result<(), String> {
    if offline() { Err(STOPPED.into()) } else { Ok(()) }
}
