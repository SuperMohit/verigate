//! Shared domain primitives and canonical artifact contracts for VeriGate.
//!
//! This crate is intended to hold reusable types that are shared by the
//! execution engine, graph store, and CLI layers.

pub mod discovery;
pub mod graph;
pub mod model;
pub mod registry;

pub use discovery::*;
pub use graph::*;
pub use model::*;
pub use registry::*;
