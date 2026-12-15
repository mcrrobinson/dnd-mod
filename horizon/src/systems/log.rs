//! Minimal logging to stderr, which the launcher captures in the game log.
//!
//! TODO(horizon-api): the mod API exposes no logger; switch when it does.

macro_rules! __log {
    ($level:literal, $($arg:tt)*) => {
        eprintln!("[dndclasses/{}] {}", $level, format_args!($($arg)*))
    };
}

macro_rules! error { ($($arg:tt)*) => { $crate::systems::log::__log!("ERROR", $($arg)*) }; }
macro_rules! warning { ($($arg:tt)*) => { $crate::systems::log::__log!("WARN", $($arg)*) }; }
macro_rules! info { ($($arg:tt)*) => { $crate::systems::log::__log!("INFO", $($arg)*) }; }
macro_rules! debug {
    ($($arg:tt)*) => {
        if cfg!(debug_assertions) {
            $crate::systems::log::__log!("DEBUG", $($arg)*)
        }
    };
}

pub(crate) use {__log, debug, error, info, warning};
