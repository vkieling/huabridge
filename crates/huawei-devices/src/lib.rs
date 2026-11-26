//! Huawei/Honor model registry.
//!
//! A profile says how a watch is reached, which authentication it uses, which documented
//! quirks apply, and whether real hardware has verified it. The registry itself is filled in
//! by lane D; Phase 0a only declares the types.

#![allow(unused_crate_dependencies)]
pub mod profile;
pub mod quirks;
pub mod registry;

pub use profile::{
    AuthHint, DeviceProfile, ModelFamily, QuirksSource, Support, TransportKind,
};
pub use quirks::Quirks;
pub use registry::{DeviceMatch, Registry, RegistryEntry, UnknownDevice};
