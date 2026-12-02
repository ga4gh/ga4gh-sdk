//! Bind metadata and the packaged provider to the exact native module/notices.
use ga4gh_extension_protocol::{connection, service_info};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn copy_input(variable: &str, out: &Path, name: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={variable}");
    env::var_os(variable).map(|path| {
        let path = PathBuf::from(path).canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", path.display());
        assert!(fs::metadata(&path).unwrap().len() <= 512 * 1024 * 1024);
        let bytes = fs::read(path).unwrap();
        assert!(!bytes.is_empty());
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        fs::write(out.join(name), bytes).unwrap();
        digest
    })
}
fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let native = copy_input("CONFIDO_NATIVE_LIBRARY", &out, "libconfido.so");
    let embedded = native.is_some();
    let notices = copy_input("CONFIDO_NATIVE_NOTICES", &out, "native-notices.zip");
    println!("cargo:rerun-if-env-changed=CONFIDO_NATIVE_CATALOG");
    println!("cargo:rerun-if-env-changed=CONFIDO_SOURCE_REVISION");
    let (source, catalog) = if embedded {
        assert_eq!(env::var("TARGET").unwrap(), "x86_64-unknown-linux-gnu");
        assert!(
            notices.is_some(),
            "packaged native composition requires notices"
        );
        let path =
            PathBuf::from(env::var_os("CONFIDO_NATIVE_CATALOG").expect("native catalog required"));
        println!("cargo:rerun-if-changed={}", path.display());
        let catalog: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(catalog["session_binding"]["c_abi_version"], 1);
        let source = env::var("CONFIDO_SOURCE_REVISION").unwrap();
        assert!(source.len() == 40 && source.bytes().all(|b| b.is_ascii_hexdigit()));
        (Some(source), catalog)
    } else {
        (None, Value::Null)
    };
    let module = if embedded {
        "pub const MODULE:&[u8]=include_bytes!(concat!(env!(\"OUT_DIR\"),\"/libconfido.so\"));\npub const NOTICES:&[u8]=include_bytes!(concat!(env!(\"OUT_DIR\"),\"/native-notices.zip\"));"
    } else {
        "pub const MODULE:&[u8]=&[]; pub const NOTICES:&[u8]=&[];"
    };
    fs::write(out.join("module.rs"), module).unwrap();
    let mut operations = vec!["admit"];
    if embedded {
        operations.extend(["appraise", "notices"]);
    }
    let contexts = if let Some(all) = catalog["contexts"].as_array() {
        all.iter()
            .filter(|v| {
                v["context"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("attested-snapshot/"))
            })
            .cloned()
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    let mut descriptor = json!({
        "name":"confido","version":env!("CARGO_PKG_VERSION"),"abi_version":1,"target":env::var("TARGET").unwrap(),
        "capabilities":{"ga4gh.attestation.verifier":[2],(service_info::CAPABILITY):[service_info::REVISION],(connection::CAPABILITY):[connection::REVISION]},
        "capability_metadata":{
            "ga4gh.attestation.verifier":{"2":{
                "operations":operations,"configuration_schema":"ga4gh.confido.configuration/2","input_schema":"confido.request/4",
                "ear_generation":"go-ear-dotted/1","contexts":contexts,
                "native_c_abi":3,"native_embedded":embedded,"native_sha256":native,"native_notices_sha256":notices,
                "scope":"evidence_only","binding_profiles":[],"confido_revision":source
            }},
            (connection::CAPABILITY):{"1":{
                "operations":["prepare","complete"],"binding_c_abi":1,"native_embedded":embedded,
                "contract":catalog["session_binding"]
            }}
        }
    });
    if !embedded {
        descriptor["capabilities"]
            .as_object_mut()
            .unwrap()
            .remove(connection::CAPABILITY);
        descriptor["capability_metadata"]
            .as_object_mut()
            .unwrap()
            .remove(connection::CAPABILITY);
    }
    fs::write(out.join("descriptor.json"), descriptor.to_string()).unwrap();
}
