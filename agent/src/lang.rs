//! The language of messages Nexus sends: alerts, the weekly report, backup and update notices.
//! The panel translates itself; this is for text that leaves the hub or is kept in the alert
//! history. One setting for the whole hub, stored with the notification channels.

#[cfg(not(test))]
mod current {
    use std::sync::atomic::{AtomicBool, Ordering};
    static GERMAN: AtomicBool = AtomicBool::new(false);
    pub fn set(on: bool) {
        GERMAN.store(on, Ordering::Relaxed);
    }
    pub fn get() -> bool {
        GERMAN.load(Ordering::Relaxed)
    }
}
pub const LANGUAGES: [&str; 2] = ["en", "de"];

pub fn set(language: &str) {
    current::set(language == "de");
}

pub fn german() -> bool {
    current::get()
}

/// `tr!("{n} updates", "{n} Aktualisierungen")`: both are `format!` strings.
#[macro_export]
macro_rules! tr {
    ($en:literal, $de:literal $(, $($arg:tt)*)?) => {
        if $crate::lang::german() {
            format!($de $(, $($arg)*)?)
        } else {
            format!($en $(, $($arg)*)?)
        }
    };
}

/// Tests run side by side, so there each has its own setting.
#[cfg(test)]
mod current {
    use std::cell::Cell;
    thread_local!(static GERMAN: Cell<bool> = const { Cell::new(false) });
    pub fn set(on: bool) {
        GERMAN.set(on);
    }
    pub fn get() -> bool {
        GERMAN.get()
    }
}
