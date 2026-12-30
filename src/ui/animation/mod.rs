//! Shared motion system for the Swarmio UI.
//!
//! Timings and easing live in [`tokens`]. Widgets should reuse [`transitions`], [`progress`] and [`interactions`] instead of embedding
//! one-off durations or animation closures.

pub mod interactions;
pub mod progress;
pub mod tokens;
pub mod transitions;
