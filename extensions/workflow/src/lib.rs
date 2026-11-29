//! Workflow provider for the GA4GH C ABI v1.
mod programmatic;
mod workflow;

use ga4gh_cli_protocol::{encode, Output, Reply, CAPABILITY, MAX_MESSAGE};
use ga4gh_extension_runtime::{Failure, Provider};
use ga4gh_sdk::workflow::PreparedInvocation;
#[derive(Default)]
struct State {
    cli: Option<PreparedInvocation>,
    api: programmatic::Preparations,
}

impl Provider for State {
    const MAX_INPUT: usize = MAX_MESSAGE;
    // Creation has always ignored configuration; retain that separate contract.
    const MAX_CONFIGURATION: usize = isize::MAX as usize;
    const INVALID_INPUT: i32 = 1;
    const PANIC_STATUS: i32 = 1;

    fn create(_: &[u8]) -> Result<Self, Failure> {
        Ok(Self::default())
    }

    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        if revision != 1 {
            return Err(Failure::new(1));
        }
        self.dispatch(capability, operation, input)
            .ok_or_else(|| Failure::new(1))
    }
}
impl State {
    fn dispatch(&mut self, capability: &[u8], operation: &[u8], input: &[u8]) -> Option<Vec<u8>> {
        let state = self;
        if capability == b"ga4gh.workflow" {
            return state.api.invoke(operation, input);
        }
        if capability != CAPABILITY.as_bytes() {
            return None;
        }
        let pending = &mut state.cli;
        match operation {
            b"execute" => {
                let invocation = serde_json::from_slice(input).ok()?;
                let reply = workflow::execute(invocation, pending)
                    .unwrap_or_else(|error| Reply::Complete(Output::failure(error)));
                encode(&reply)
                    .or_else(|error| encode(&Reply::Complete(Output::failure(error))))
                    .ok()
            }
            b"wes_outcome" => encode(
                &workflow::finish(pending.take()?, serde_json::from_slice(input).ok()?).ok()?,
            )
            .ok(),
            _ => None,
        }
    }
}

ga4gh_extension_runtime::export_provider!(
    State,
    include_bytes!(concat!(env!("OUT_DIR"), "/descriptor.json"))
);
