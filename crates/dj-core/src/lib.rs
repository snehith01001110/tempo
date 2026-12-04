//! Domain types, configuration and the `Timeline` contract shared by every other crate.
//!
//! This crate performs no I/O. Its central contract is [`timeline::Timeline`]: the planner
//! compiles musical decisions into one, and the engine executes it without knowing any music
//! theory.

/// The product's name wherever a person reads it (ADR 0041): the console's window title and
/// first screen (the UI keeps the same name in `ui/src/product.ts`), the folder picker's
/// prompt, the API document's title. It is the one place to change when a name is cleared.
/// The `dj` command and the state directory (`~/Library/Application Support/dj`) keep their
/// names: renaming the directory needs a migration, a follow-up for when the name is chosen.
pub const PRODUCT_NAME: &str = "dj";

pub mod analysis;
pub mod character;
pub mod config;
pub mod decode;
pub mod feedback;
pub mod ids;
pub mod mashup;
pub mod music;
pub mod stems;
pub mod timeline;
pub mod transition;
pub mod visuals;
pub mod words;

#[cfg(test)]
pub(crate) mod golden;
