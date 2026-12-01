//! Domain types, configuration and the `Timeline` contract shared by every other crate.
//!
//! This crate performs no I/O.

pub mod config;
pub mod ids;

#[cfg(test)]
pub(crate) mod golden;
