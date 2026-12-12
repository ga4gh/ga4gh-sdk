//! Reading the JSON that result classes keep, parsing response bodies, and errors for
//! responses that don't fit.

use crate::utils::convert::to_python;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::PyType;
use serde_json::Value;

/// A field of a JSON object as a Python object, or `None` if it is missing or `null`.
pub fn field(py: Python<'_>, raw: &Value, key: &str) -> PyResult<Option<Py<PyAny>>> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => to_python(py, value).map(Some),
    }
}

/// The message for a response of `api` that doesn't fit its models.
pub fn invalid_response_text(api: &str, error: impl std::fmt::Display) -> String {
    format!("Invalid {api} response: {error}")
}

/// A `RuntimeError` for a response of `api` that doesn't fit its models.
pub fn invalid_response(api: &str, error: impl std::fmt::Display) -> PyErr {
    PyRuntimeError::new_err(invalid_response_text(api, error))
}

/// Parses the JSON text of a response of `api`. Errors are `RuntimeError`s.
pub fn parse_body(api: &str, body: &str) -> PyResult<Value> {
    serde_json::from_str(body).map_err(|error| invalid_response(api, error))
}

/// Builds the `__reduce__` tuple `(type(self), (raw_dict,), state)` for a JSON-backed view
/// class, reading subclass state with `__getstate__()` so `__dict__`, `__slots__`, mixed
/// state, and custom `__getstate__` overrides are preserved.
#[allow(clippy::type_complexity)]
pub fn reduce_raw_view<'py>(
    slf: &Bound<'py, PyAny>,
    raw: &Value,
) -> PyResult<(Bound<'py, PyType>, (Py<PyAny>,), Bound<'py, PyAny>)> {
    let raw = to_python(slf.py(), raw)?;
    let state = slf.call_method0("__getstate__")?;
    Ok((slf.get_type(), (raw,), state))
}

/// Adds the read-only `inner()` and `raw()` accessors to a result class that keeps a JSON
/// value in `raw` and its model in `inner`; both describe one value.
///
/// Most classes parse `inner` from the JSON they are given; the TRS classes serialize `raw`
/// from the model of the TRS client. The fields are private, so that extension crates
/// can't change one without the other. See `docs/state_ownership.md` ("Python views").
macro_rules! view_accessors {
    ($view:ty, $model:ty) => {
        impl $view {
            /// The model of [`raw()`](Self::raw); it describes the same JSON value.
            ///
            /// Scalar getters read it; nested values and fields that the models don't
            /// know come from `raw()`. To change a value, change a copy of `raw()` and
            /// build a new instance from it, so that unknown fields and explicit `null`s
            /// stay; the TRS classes are built from a changed model with `new`.
            pub fn inner(&self) -> &$model {
                &self.inner
            }

            /// The JSON that the class describes: the value that its getters, `json()` and
            /// `to_dict()` return, including fields that the models don't know.
            pub fn raw(&self) -> &serde_json::Value {
                &self.raw
            }
        }
    };
}
pub(crate) use view_accessors;

/// Test helpers for the result classes.
///
/// The default `extension-module` feature doesn't link libpython, so `cargo test` can't run
/// code that builds a Python exception. The tests build the classes with the constructors
/// that return `Result<_, String>` (`parse`, `build`), which the public constructors share.
#[cfg(test)]
pub(crate) mod tests {
    use serde::de::DeserializeOwned;
    use serde_json::Value;
    use std::fmt::Debug;

    /// Checks that a result class's `inner()`, `raw()` and `json()` describe `expected`.
    pub(crate) fn assert_describes<M: DeserializeOwned + PartialEq + Debug>(
        inner: &M,
        raw: &Value,
        json: &str,
        expected: &Value,
    ) {
        assert_eq!(raw, expected);
        assert_eq!(&serde_json::from_str::<Value>(json).unwrap(), expected);
        assert_eq!(
            inner,
            &serde_json::from_value::<M>(expected.clone()).unwrap()
        );
    }
}
