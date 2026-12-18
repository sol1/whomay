//! Domain model and pure computations for whomay.
//!
//! Nothing in this crate does I/O. Everything is testable without a database,
//! which is what makes simulation ("what changes if I add this grant?") cheap.

#![forbid(unsafe_code)]

pub mod derive;
pub mod ids;
pub mod model;
pub mod support;

pub use ids::*;
pub use model::*;
