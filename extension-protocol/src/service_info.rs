//! Revision 1 of the raw Service Info observer capability.
//!
//! The operation receives the exact UTF-8 response body and returns a JSON
//! envelope. `result` is arbitrary provider JSON; artifacts are UTF-8 text.
//! Interpretation, storage and resource policy belong to the caller.
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{borrow::Cow, fmt};

/// Capability advertised in the native descriptor and installation manifest.
pub const CAPABILITY: &str = "ga4gh.service-info.observer";
/// Supported wire revision.
pub const REVISION: u32 = 1;
/// Operation accepting a raw Service Info response body.
pub const ON_RESPONSE: &str = "on_response";

/// Opaque text artifact. Providers can borrow strings via `Cow::Borrowed`;
/// the bounded decoder returns owned strings. Like `Reply`, this type does not
/// implement `Debug`: all three fields may contain sensitive provider text.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact<'a> {
    /// Provider-defined label, never a filesystem path.
    pub name: Cow<'a, str>,
    /// Provider-defined media type; the protocol does not interpret it.
    pub media_type: Cow<'a, str>,
    /// UTF-8 content, potentially sensitive.
    pub content: Cow<'a, str>,
}

/// Observer envelope. A provider can serialize a typed result and borrowed
/// artifacts directly; the receiving side retains the result as raw JSON.
///
/// Debug output is intentionally not derived: results and artifacts may contain
/// sensitive data. Native boundaries still carry bytes, never this Rust type.
#[derive(Serialize)]
pub struct Reply<'a, R> {
    /// Arbitrary provider-defined JSON; no trust semantics are imposed here.
    pub result: R,
    /// Optional text artifacts; an empty list is omitted when encoding.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<Artifact<'a>>,
}

impl<R: Serialize> Reply<'_, R> {
    /// Encode the envelope directly, without an intermediate JSON value tree.
    ///
    /// Uses serde_json conversions, including encoding non-finite `f32`/`f64`
    /// values as JSON null. Providers needing stricter numeric semantics must
    /// validate their typed result before encoding or supply a custom serializer.
    /// An existing `RawValue` is emitted without numeric conversion.
    ///
    /// Returns serialization errors from the result or serde_json. The caller
    /// owns output-size policy and safe errors.
    pub fn encode(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }
}

/// An owned reply with opaque result tokens and their original inner formatting.
pub type DecodedReply = Reply<'static, Box<RawValue>>;

/// Decode one complete revision 1 envelope with a host-selected artifact limit.
///
/// Rejects unknown/duplicate envelope or artifact fields, missing required
/// fields, invalid types and trailing input. Omitted `artifacts` means empty.
/// The first excess artifact is rejected before decoding any of its fields.
/// `result` accepts any JSON value, including null, without numeric conversion.
///
/// The caller must bound the encoded reply *before* copying it out of a native
/// buffer. This decoder limits artifact count, not input size or host retention.
/// Errors can contain field names from the input; callers own safe diagnostics.
pub fn decode_reply<const MAX_ARTIFACTS: usize>(input: &[u8]) -> serde_json::Result<DecodedReply> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct WireReply<const MAX: usize> {
        result: Box<RawValue>,
        #[serde(default, deserialize_with = "deserialize_artifacts::<_, MAX>")]
        artifacts: Vec<Artifact<'static>>,
    }
    let reply: WireReply<MAX_ARTIFACTS> = serde_json::from_slice(input)?;
    Ok(Reply {
        result: reply.result,
        artifacts: reply.artifacts,
    })
}

fn deserialize_artifacts<'de, D: serde::Deserializer<'de>, const MAX: usize>(
    decoder: D,
) -> Result<Vec<Artifact<'static>>, D::Error> {
    use serde::de::{DeserializeSeed, Error, SeqAccess, Visitor};
    struct Artifacts<const MAX: usize>;
    struct RejectExtra;
    impl<'de> DeserializeSeed<'de> for RejectExtra {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, _: D) -> Result<(), D::Error> {
            Err(D::Error::custom("Too many Service Info observer artifacts"))
        }
    }
    impl<'de, const MAX: usize> Visitor<'de> for Artifacts<MAX> {
        type Value = Vec<Artifact<'static>>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX} Service Info observer artifacts")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut artifacts = Vec::new();
            while artifacts.len() < MAX {
                match seq.next_element()? {
                    Some(artifact) => artifacts.push(artifact),
                    None => return Ok(artifacts),
                }
            }
            seq.next_element_seed(RejectExtra)?;
            Ok(artifacts)
        }
    }
    decoder.deserialize_seq(Artifacts::<MAX>)
}
