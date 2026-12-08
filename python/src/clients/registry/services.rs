//! Service results of the registry.

use super::helpers::invalid_response;
use crate::utils::convert::to_python;
use crate::utils::json::view_accessors;
use ga4gh_sdk::clients::registry::models::ExternalService;
use pyo3::prelude::*;
use serde_json::Value;

/// A service of a Service Registry, with its base URL and its JSON.
///
/// `json()` and `to_dict()` return the service as JSON, including fields that the Service
/// Registry models don't know.
#[pyclass(name = "ExternalService", module = "ga4gh_sdk", subclass)]
#[derive(Clone)]
pub struct PyExternalService {
    /// The service in the Service Registry model.
    inner: ExternalService,
    /// The service as JSON; derived from `inner`.
    raw: Value,
}

view_accessors!(PyExternalService, ExternalService);

impl PyExternalService {
    fn build(inner: ExternalService) -> serde_json::Result<Self> {
        Ok(Self {
            raw: serde_json::to_value(&inner)?,
            inner,
        })
    }

    /// Wraps a service of the Rust client, keeping its JSON.
    pub fn new(inner: ExternalService) -> PyResult<Self> {
        Self::build(inner).map_err(invalid_response)
    }
}

#[pymethods]
impl PyExternalService {
    /// The service's ID, such as `"org.example.tes"`.
    #[getter]
    fn id(&self) -> String {
        self.inner().id.clone()
    }

    /// The service's name.
    #[getter]
    fn name(&self) -> String {
        self.inner().name.clone()
    }

    /// The service's type as a `dict` with `group`, `artifact` and `version`.
    #[getter]
    fn r#type(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.raw()["type"])
    }

    /// The artifact of the service's type, such as `"tes"`, as the registry sent it.
    #[getter]
    fn artifact(&self) -> String {
        self.inner().r#type.artifact.clone()
    }

    /// The service's description.
    #[getter]
    fn description(&self) -> Option<String> {
        self.inner().description.clone()
    }

    /// The organization that provides the service, as a `dict` with `name` and `url`.
    #[getter]
    fn organization(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, &self.raw()["organization"])
    }

    /// The URL to contact the service's provider, such as a `mailto:` URL.
    #[getter]
    fn contact_url(&self) -> Option<String> {
        self.inner().contact_url.clone()
    }

    /// The URL of the service's documentation.
    #[getter]
    fn documentation_url(&self) -> Option<String> {
        self.inner().documentation_url.clone()
    }

    /// When the service was first deployed, as the registry sent it (RFC 3339).
    #[getter]
    fn created_at(&self) -> Option<String> {
        self.inner().created_at.clone()
    }

    /// When the service was last updated, as the registry sent it (RFC 3339).
    #[getter]
    fn updated_at(&self) -> Option<String> {
        self.inner().updated_at.clone()
    }

    /// The service's environment, such as `"prod"` or `"test"`.
    #[getter]
    fn environment(&self) -> Option<String> {
        self.inner().environment.clone()
    }

    /// The version of the service.
    #[getter]
    fn version(&self) -> String {
        self.inner().version.clone()
    }

    /// The service's base URL: the API root to configure a client of its type with.
    #[getter]
    fn url(&self) -> String {
        self.inner().url.clone()
    }

    /// Gives the service as JSON text.
    pub fn json(&self) -> String {
        self.raw().to_string()
    }

    /// Gives the service as a new `dict`.
    pub fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        to_python(py, self.raw())
    }

    fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
        let name = slf.get_type().qualname()?;
        let id = slf.getattr("id")?.repr()?;
        let artifact = slf.getattr("artifact")?.repr()?;
        let url = slf.getattr("url")?.repr()?;
        Ok(format!("{name}(id={id}, artifact={artifact}, url={url})"))
    }
}

// The tests call `build`, which `new` shares (see `utils::json::tests`).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::json::tests::assert_describes;
    use serde_json::json;

    #[test]
    fn a_service_describes_its_json() {
        let service = json!({
            "id": "org.example.tes",
            "name": "Example TES",
            "type": {"group": "org.ga4gh", "artifact": "tes", "version": "1.1.0", "x_type": 1},
            "organization": {"name": "Example", "url": "https://example.org", "logo": "l"},
            "version": "1.0.0",
            "url": "https://example.org/ga4gh/tes/v1",
            "x_sync": {"kept": true}
        });
        let mut given = service.clone();
        given["description"] = Value::Null;
        let view = PyExternalService::build(serde_json::from_value(given).unwrap()).unwrap();
        // The models serialize unknown fields, and leave out the ones that are `null`.
        assert_describes(view.inner(), view.raw(), &view.json(), &service);
        assert_eq!(view.inner().description, None);
        assert_eq!(view.inner().extra["x_sync"], json!({"kept": true}));
        assert_eq!(view.inner().r#type.extra["x_type"], json!(1));
    }
}
