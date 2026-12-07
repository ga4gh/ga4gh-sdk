//! Argument and model helpers shared by the Service Registry binding; no Python classes.

use crate::utils::json;
use ga4gh_sdk::clients::registry::models::ExternalService;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use serde::Serialize;
use serde_json::Value;

/// The API name in messages about responses that don't fit the models.
const API: &str = "Service Registry";

/// A model as JSON. The models serialize their unknown fields too.
pub(super) fn to_raw(value: &impl Serialize) -> PyResult<Value> {
    serde_json::to_value(value).map_err(invalid_response)
}

/// A `RuntimeError` for a Service Registry response that doesn't fit its models.
pub(super) fn invalid_response(error: impl std::fmt::Display) -> PyErr {
    json::invalid_response(API, error)
}

/// Checks the `artifact` filter of `list_services()`: an empty one raises `ValueError`.
pub(super) fn require_artifact(artifact: Option<&str>) -> PyResult<()> {
    match artifact {
        Some("") => Err(PyValueError::new_err("artifact must not be empty")),
        _ => Ok(()),
    }
}

/// Whether a service is of the type `artifact`, ignoring ASCII case as the CLI's
/// `registry list --type` does; `None` matches every service.
pub(super) fn matches_artifact(service: &ExternalService, artifact: Option<&str>) -> bool {
    artifact.is_none_or(|artifact| service.r#type.artifact.eq_ignore_ascii_case(artifact))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ga4gh_sdk::clients::registry::models::{ServiceOrganization, ServiceType};

    fn service(artifact: &str) -> ExternalService {
        ExternalService::new(
            "id".into(),
            "Name".into(),
            ServiceType::new("org.ga4gh".into(), artifact.into(), "1.1.0".into()),
            ServiceOrganization::new("Example".into(), "https://example.org".into()),
            "1.0.0".into(),
            "https://example.org".into(),
        )
    }

    #[test]
    fn artifacts_match_ignoring_ascii_case() {
        assert!(matches_artifact(&service("tes"), Some("TES")));
        assert!(matches_artifact(&service("TES"), Some("tes")));
        assert!(matches_artifact(&service("tes"), None));
        assert!(!matches_artifact(&service("tes"), Some("wes")));
        assert!(!matches_artifact(&service("tes"), Some("tes ")));
    }
}
