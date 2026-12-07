//! The Service Registry client and its Python methods.

use super::helpers::{matches_artifact, require_artifact, to_raw};
use super::services::PyExternalService;
use crate::utils::convert::{check_extra_args, to_python};
use crate::utils::runtime::request;
use crate::utils::validate::require_id;
use crate::{PyConfiguration, PyTransport};
use ga4gh_sdk::clients::registry::ServiceRegistry;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyTuple, PyType};

/// A GA4GH Service Registry client (Service Registry 1.0), to discover services.
///
/// Building the client sends no request, and reads send no token unless the configuration
/// has one. Service IDs are sent as one percent-encoded URL path segment; empty IDs, `.`
/// and `..` raise `ValueError` before a request. Failed requests, such as for a missing
/// service (404), and responses that don't fit the Service Registry models raise
/// `RuntimeError`.
#[pyclass(name = "ServiceRegistry", module = "ga4gh_sdk", subclass)]
pub struct PyServiceRegistry {
    /// The library client, for Rust extension crates.
    pub inner: ServiceRegistry,
}

impl PyServiceRegistry {
    /// Builds a client for Rust extension crates; it sends no request.
    pub fn new(config: &PyConfiguration) -> Self {
        Self {
            inner: ServiceRegistry::new(&config.inner),
        }
    }
}

#[pymethods]
impl PyServiceRegistry {
    #[new]
    #[classmethod]
    #[pyo3(signature = (config, *args, **kwargs))]
    fn py_new(
        cls: &Bound<'_, PyType>,
        config: &PyConfiguration,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        check_extra_args::<Self>(cls, args, kwargs)?;
        Ok(Self::new(config))
    }

    /// The client's configuration.
    #[getter]
    fn config(&self) -> PyConfiguration {
        PyConfiguration {
            inner: self.inner.configuration().clone(),
        }
    }

    /// A transport with the client's configuration, for further endpoints.
    #[getter]
    fn transport(&self) -> PyTransport {
        PyTransport {
            inner: self.inner.transport().clone(),
        }
    }

    /// Lists the services in the registry.
    ///
    /// Args:
    ///     artifact: Only services whose type has this artifact, such as `"tes"`; the case
    ///         is ignored. The registry sends all services, and the client filters them.
    ///
    /// Returns:
    ///     The services, in the registry's order.
    ///
    /// Raises:
    ///     ValueError: `artifact` is empty.
    ///     RuntimeError: The request failed.
    #[pyo3(signature = (*, artifact=None))]
    pub fn list_services(
        &self,
        py: Python<'_>,
        artifact: Option<&str>,
    ) -> PyResult<Vec<PyExternalService>> {
        require_artifact(artifact)?;
        let services = request(py, "list services", || self.inner.list_services())?;
        services
            .into_iter()
            .filter(|service| matches_artifact(service, artifact))
            .map(PyExternalService::new)
            .collect()
    }

    /// Gets one service by its ID.
    ///
    /// Args:
    ///     id: The service's ID.
    ///
    /// Returns:
    ///     The service.
    ///
    /// Raises:
    ///     ValueError: `id` is empty, `.` or `..`.
    ///     RuntimeError: The request failed, for example because the service doesn't exist.
    pub fn get_service(&self, py: Python<'_>, id: &str) -> PyResult<PyExternalService> {
        require_id(id, "service ID")?;
        let service = request(py, "get service", || self.inner.get_service(id))?;
        PyExternalService::new(service)
    }

    /// Lists the types of the services in the registry.
    ///
    /// Returns:
    ///     The types as `dict`s, such as
    ///     `{"group": "org.ga4gh", "artifact": "tes", "version": "1.1.0"}`.
    ///
    /// Raises:
    ///     RuntimeError: The request failed.
    pub fn list_service_types(&self, py: Python<'_>) -> PyResult<Vec<Py<PyAny>>> {
        let types = request(py, "list service types", || self.inner.list_service_types())?;
        types
            .iter()
            .map(|service_type| to_python(py, &to_raw(service_type)?))
            .collect()
    }

    /// Reads the service info of the registry itself.
    ///
    /// Returns:
    ///     The service info as a `dict`.
    ///
    /// Raises:
    ///     RuntimeError: The request failed.
    pub fn service_info(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let service = request(py, "get service info", || self.inner.service_info())?;
        to_python(py, &to_raw(&service)?)
    }
}
