//! Standalone observer demonstrating the JSON protocol over native C ABI v1.
use ga4gh_extension_protocol::service_info::{Artifact, Reply, CAPABILITY, ON_RESPONSE, REVISION};
use ga4gh_extension_runtime::{Failure, Provider};
use serde_json::value::RawValue;

struct Observer;
impl Provider for Observer {
    const MAX_INPUT: usize = 8 << 20;
    const INVALID_INPUT: i32 = 1;
    const PANIC_STATUS: i32 = 3;

    fn create(_: &[u8]) -> Result<Self, Failure> {
        Ok(Self)
    }

    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        if capability != CAPABILITY.as_bytes()
            || revision != REVISION
            || operation != ON_RESPONSE.as_bytes()
        {
            return Err(Failure::new(2));
        }
        let raw: &RawValue = serde_json::from_slice(input).map_err(|_| Failure::new(1))?;
        Reply {
            result: raw,
            artifacts: vec![Artifact {
                name: "response".into(),
                media_type: "application/json".into(),
                content: raw.get().into(),
            }],
        }
        .encode()
        .map_err(|_| Failure::new(3))
    }
}

ga4gh_extension_runtime::export_provider!(
    Observer,
    include_bytes!(concat!(env!("OUT_DIR"), "/descriptor.json"))
);
