use crate::utils::convert::check_extra_args;
use crate::PyConfiguration;
use ga4gh_sdk::clients::serviceinfo::ServiceInfo;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple, PyType};

/// Reads a service's service info.
#[pyclass(name = "ServiceInfo", module = "ga4gh_sdk", subclass)]
pub struct PyServiceInfo {
    pub inner: ServiceInfo,
}

impl PyServiceInfo {
    pub fn new(py_config: &PyConfiguration) -> PyResult<Self> {
        let service_info = ServiceInfo::new(&py_config.inner)
            .map_err(|error| pyo3::exceptions::PyValueError::new_err(error.to_string()))?;
        Ok(PyServiceInfo {
            inner: service_info,
        })
    }
}

#[pymethods]
impl PyServiceInfo {
    #[new]
    #[classmethod]
    #[pyo3(signature = (py_config, *args, **kwargs))]
    fn py_new(
        cls: &Bound<'_, PyType>,
        py_config: &PyConfiguration,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        check_extra_args::<Self>(cls, args, kwargs)?;
        Self::new(py_config)
    }

    /// Returns a reader with explicitly initialised Service Info observers.
    ///
    /// Responses superseded before dispatch skip callbacks; running callbacks finish.
    ///
    /// Args:
    ///     observers: Trusted native instances negotiated for observer revision 1.
    ///
    /// Returns:
    ///     A new reader sharing observation records with its clones.
    ///
    /// Raises:
    ///     ValueError: More than 16 observers or an unsupported interface revision.
    fn with_observers(
        &self,
        py: Python<'_>,
        observers: Vec<Py<crate::utils::extensions::PyExtensionInstance>>,
    ) -> PyResult<Self> {
        let observers = observers
            .iter()
            .map(|o| o.borrow(py).inner().clone())
            .collect();
        let client = self.inner.clone();
        py.detach(move || client.with_observers(observers))
            .map(|inner| Self { inner })
            .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))
    }

    /// Returns the latest opaque observer results and artifact metadata.
    ///
    /// Results, endpoint URLs and artifact content may contain sensitive data.
    /// Each result is original JSON text; decode it explicitly when needed.
    /// Artifact paths use lossless Python filesystem decoding.
    /// The returned snapshot owns content, but does not pin temporary files.
    /// Paths remain valid only while the reader retains the records; a concurrent
    /// replacement or eviction can invalidate them. Use content for a stable copy.
    /// An HTTP failure retains previous records with their original timestamps.
    /// The cache retains at most 16 completed endpoints and 64 MiB of encoded replies.
    ///
    /// Returns:
    ///     Records with provider, endpoint, response digest, observation time,
    ///     result, safe error classification and artifacts with content and path.
    fn extension_records(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let records = PyList::empty(py);
        for record in self.inner.extension_records() {
            let item = PyDict::new(py);
            item.set_item("provider", &record.provider)?;
            item.set_item("endpoint", &record.endpoint)?;
            item.set_item("response_sha256", &record.response_sha256)?;
            item.set_item(
                "observed_at_unix_ms",
                record
                    .observed_at
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis(),
            )?;
            // Preserve the opaque value without a serde_json::Value or Python
            // numeric conversion. The caller chooses how to parse the JSON.
            item.set_item("result", record.result.as_ref().map(|value| value.get()))?;
            let error = record
                .error
                .as_ref()
                .map(|error| -> PyResult<_> {
                    let value = PyDict::new(py);
                    if let Some(native) =
                        error.downcast_ref::<ga4gh_sdk::utils::extension::ExtensionError>()
                    {
                        value.set_item("kind", format!("{:?}", native.kind))?;
                        value.set_item("status", native.status)?;
                    } else {
                        value.set_item("kind", "ObserverFailure")?;
                    }
                    Ok(value)
                })
                .transpose()?;
            item.set_item("error", error)?;
            let artifacts = PyList::empty(py);
            for artifact in &record.artifacts {
                let value = PyDict::new(py);
                value.set_item("name", &artifact.name)?;
                value.set_item("media_type", &artifact.media_type)?;
                value.set_item("content", artifact.content())?;
                // OsStr uses Python filesystem decoding, including Unix
                // surrogateescape, while retaining the existing str API.
                value.set_item("temporary_path", artifact.path().as_os_str())?;
                artifacts.append(value)?;
            }
            item.set_item("artifacts", artifacts)?;
            records.append(item)?;
        }
        Ok(records.into_any().unbind())
    }

    /// Reads the service info.
    ///
    /// Returns:
    ///     The service info as formatted text (`"Service: ..."`), not as a typed model.
    ///
    /// Raises:
    ///     RuntimeError: The request failed, for example because of conflicting
    ///         credentials, or the response is not a service info.
    pub fn get_service_info(&self, py: Python<'_>) -> PyResult<String> {
        crate::utils::runtime::io(py, |rt| {
            rt.block_on(self.inner.get())
                .map(|service| format!("Service: {service:?}"))
                .map_err(|e| format!("Failed to get service info: {e}"))
        })
    }
}
