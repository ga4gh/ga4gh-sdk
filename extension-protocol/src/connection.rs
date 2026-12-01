//! Generic connection-admission calls. Provider state, bootstrap bytes and the
//! meaning of acceptance belong to the extension, not the host SDK.
use serde::{Deserialize, Serialize};

/// Transport hook negotiated by name and positive interface revision.
pub const CAPABILITY: &str = "ga4gh.transport.connection";
/// This protocol's revision, independent of native ABI and provider versions.
pub const REVISION: u32 = 1;
/// Prepare a fresh connection-local exchange from caller-selected configuration.
pub const PREPARE: &str = "prepare";
/// Decide admission using locally derived TLS context and the bootstrap response.
pub const COMPLETE: &str = "complete";
/// Host bound for serialized native arguments and replies.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// Host bound for bootstrap request and response bodies.
pub const MAX_BOOTSTRAP: usize = 64 * 1024;

/// Information supplied before establishing a new connection. No credentials.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    /// HTTPS origin of the intended service, without application path or query.
    pub origin: String,
}

/// Provider-selected ordinary TLS exporter parameters.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exporter {
    /// Printable ASCII application label starting with `EXPORTER-`, at most 249 bytes.
    pub label: String,
    /// Exact context bytes selected by the provider.
    pub context: Vec<u8>,
    /// Requested output length; the host supports 1 through 1024 bytes.
    pub length: usize,
}

/// One credential-free HTTP POST below the service API root.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bootstrap {
    /// API-relative path; the host enforces containment and never follows redirects.
    pub path: String,
    /// Exact request body, opaque to the host.
    pub body: Vec<u8>,
    /// HTTP Content-Type, validated as a header value by the host.
    pub content_type: String,
}

/// Result of `prepare`. The SDK validates transport limits, not provider policy.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Exact ordinary exporter request.
    pub exporter: Exporter,
    /// Only exchange permitted before admission.
    pub bootstrap: Bootstrap,
    /// Opaque local state returned only to the originating completion call.
    pub state: Vec<u8>,
    /// Explicit certificate trust store in PEM; absence uses host roots.
    pub root_certificate_pem: Option<String>,
}

/// Input to `complete`, assembled from the owned connection and its response.
/// Default diagnostics must never display this payload.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Complete {
    /// Local state from this operation's plan, never taken from the peer.
    pub state: Vec<u8>,
    /// Ordinary exporter bytes derived on the actual TLS connection.
    pub exporter: Vec<u8>,
    /// Authenticated peer leaf certificate in DER form.
    pub peer_certificate_der: Vec<u8>,
    /// Bootstrap HTTP status. It is interpreted by the provider.
    pub status: u16,
    /// Exact bounded bootstrap response body, opaque to the host.
    pub body: Vec<u8>,
}

/// Explicit transport permission for this connection and operation only.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    /// `false` denies dispatch. A malformed/missing decision is also a failure.
    pub allow: bool,
}
