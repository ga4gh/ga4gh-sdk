//! Python bindings of the Service Registry client.
//!
//! `ServiceRegistry` wraps the Rust [`ServiceRegistry`](ga4gh_sdk::clients::registry::ServiceRegistry)
//! client. `ExternalService` is a service of the registry that keeps the JSON of the Rust
//! model, including fields that the Service Registry models don't know.
//!
//! The modules:
//!
//! - `client`: `ServiceRegistry`, the client.
//! - `services`: `ExternalService`.
//! - `helpers`: functions shared by this binding; no Python classes.
//!
//! Helpers that other service bindings can use as they are go to `crate::utils` instead,
//! such as `utils::json` and `utils::validate`.

mod client;
mod helpers;
mod services;

pub use client::PyServiceRegistry;
pub use services::PyExternalService;

use pyo3::prelude::*;

/// Registers the Service Registry classes in a module.
pub fn register(_py: Python<'_>, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyServiceRegistry>()?;
    m.add_class::<PyExternalService>()?;
    Ok(())
}
