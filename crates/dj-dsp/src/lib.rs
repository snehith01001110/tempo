//! Real-time-safe DSP for the render thread.
//!
//! Everything in this crate is usable on the real-time thread: no allocation after
//! construction, no locks, no syscalls, no logging, and no panics on valid input.
//! Implemented in M2 (isolator EQ, SVF filter, echo, limiter, smoothed gain, stretcher wrapper).
