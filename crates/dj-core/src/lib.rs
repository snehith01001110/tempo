//! Domain types, configuration and the `Timeline` contract shared by every other crate.
//!
//! This crate performs no I/O. Its central contract is [`timeline::Timeline`]: the planner
//! compiles musical decisions into one, and the engine executes it without knowing any music
//! theory.

pub mod analysis;
pub mod config;
pub mod decode;
pub mod feedback;
pub mod ids;
pub mod music;
pub mod stems;
pub mod timeline;
pub mod transition;
pub mod visuals;

#[cfg(test)]
pub(crate) mod golden;
