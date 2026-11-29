//! Independently compiled provider using public runtime APIs only.
use ga4gh_extension_runtime::{Failure, Provider};

struct Echo(Vec<u8>);
impl Provider for Echo {
    const MAX_INPUT: usize = 1024;
    const INVALID_INPUT: i32 = 1;
    const PANIC_STATUS: i32 = 3;
    fn create(configuration: &[u8]) -> Result<Self, Failure> {
        Ok(Self(configuration.to_vec()))
    }
    fn invoke(
        &mut self,
        capability: &[u8],
        revision: u32,
        operation: &[u8],
        input: &[u8],
    ) -> Result<Vec<u8>, Failure> {
        if capability != b"downstream.echo" || revision != 1 || operation != b"echo" {
            return Err(Failure::new(2));
        }
        Ok([self.0.as_slice(), input].concat())
    }
}
ga4gh_extension_runtime::export_provider!(
    Echo,
    concat!(
        r#"{"name":"downstream-echo","version":"1.0.0","abi_version":1,"target":""#,
        env!("DOWNSTREAM_NATIVE_TARGET"),
        r#"","capabilities":{"downstream.echo":[1]}}"#
    )
    .as_bytes()
);
