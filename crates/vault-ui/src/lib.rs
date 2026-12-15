//! PassVault's user interface: the `.slint` files in `ui/` and the Rust code Slint generates from them.
//!
//! This crate has no handwritten logic. It exists as a crate of its own because the code Slint generates
//! contains `unsafe` (the toolkit's internal type tables), and keeping it here lets every other PassVault
//! crate, the ones with handwritten code, forbid `unsafe` completely.

// Generated code: the toolkit decides how it looks, so our lint rules do not apply to it.
#[allow(
    unsafe_code,
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::restriction,
    missing_debug_implementations,
    unreachable_pub
)]
mod generated {
    slint::include_modules!();
}

pub use generated::*;

// Test support: it exists to stop a test loudly when something is wrong, so panicking is its job.
#[cfg(feature = "testing")]
#[allow(clippy::expect_used, clippy::missing_panics_doc)]
pub mod testing;
