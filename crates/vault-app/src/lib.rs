//! The PassVault desktop application: the logic behind the screens in `vault-ui`.
//!
//! `vault-ui` holds the generated interface and no decisions. This crate holds everything that decides
//! something: what the list shows, what a click does, when the vault locks, what is copied and when it is
//! taken back. The pure parts (dates, settings, the clipboard timer, the file picker's rules, password
//! strength) have their own modules and unit tests; [`app`] connects them to the interface.

#![forbid(unsafe_code)]
#![allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::format_push_string,
    clippy::needless_pass_by_value,
    clippy::items_after_statements
)]

pub mod app;
pub mod autostart;
pub mod browse;
pub mod clipboard;
pub mod instance;
pub mod picker;
pub mod run;
pub mod settings;
pub mod strength;
pub mod timefmt;
pub mod window;
