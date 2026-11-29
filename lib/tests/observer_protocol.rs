//! A provider built in its own workspace, loaded through the actual native host.
#![cfg(feature = "observer-protocol-tests")]
use ga4gh_extension_protocol::service_info::{decode_reply, CAPABILITY, ON_RESPONSE, REVISION};
use ga4gh_sdk::utils::{extension::ExtensionErrorKind, extension_manager::ExtensionManager};

#[tokio::test]
async fn standalone_observer_preserves_opaque_results_through_the_native_host() {
    let directory = tempfile::tempdir().unwrap();
    let mut manager = ExtensionManager::with_paths(
        directory.path().join("registry.json"),
        directory.path().join("installed"),
    )
    .unwrap();
    manager
        .add_extension(
            std::env::var("GA4GH_OBSERVER_MANIFEST").expect("run make observer-protocol"),
        )
        .await
        .unwrap();
    manager
        .enable_extension("example-service-info-observer")
        .unwrap();
    let resolved = manager
        .resolve(
            "example-service-info-observer",
            None,
            None,
            &[(CAPABILITY.into(), vec![REVISION])].into(),
        )
        .unwrap();
    // This test explicitly trusts the just-built local provider.
    let observer = unsafe { manager.create_instance(&resolved, b"{}") }.unwrap();
    drop(manager);
    let raw = br#"{ "large":18446744073709551616012345, "decimal":1.2300, "small":1e-400 }"#;
    let bytes = observer
        .invoke_bounded(CAPABILITY, ON_RESPONSE, raw, 64 << 20)
        .unwrap();
    let reply = decode_reply::<16>(&bytes).unwrap();
    assert_eq!(reply.result.get().as_bytes(), raw);
    assert_eq!(reply.artifacts[0].name, "response");
    assert_eq!(reply.artifacts[0].content.as_bytes(), raw);
    assert_eq!(reply.artifacts[0].media_type, "application/json");
    assert!(observer
        .invoke_bounded(CAPABILITY, ON_RESPONSE, raw, 1)
        .is_err());
    let error = observer
        .invoke(CAPABILITY, ON_RESPONSE, b"invalid JSON")
        .unwrap_err();
    assert_eq!(error.kind, ExtensionErrorKind::InvocationFailed);
    assert_eq!(error.status, Some(1));

    // Paired migration check: use the standalone provider through the real
    // Service Info host, not just a direct capability invocation.
    use ga4gh_sdk::{clients::serviceinfo::ServiceInfo, utils::configuration::Configuration};
    let mut server = mockito::Server::new_async().await;
    let response = server
        .mock("GET", "/service-info")
        .with_body(raw.as_slice())
        .create_async()
        .await;
    let config = Configuration::new(server.url().parse().unwrap());
    let client = ServiceInfo::new(&config)
        .unwrap()
        .with_observers(vec![observer])
        .unwrap();
    assert_eq!(client.get_raw().await.unwrap().as_bytes(), raw);
    let record = client.extension_records().pop().unwrap();
    assert!(record.error.is_none());
    assert_eq!(record.result.as_ref().unwrap().get().as_bytes(), raw);
    assert_eq!(record.artifacts[0].content().as_bytes(), raw);
    let path = record.artifacts[0].path().to_owned();
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    drop(client);
    assert!(path.exists());
    drop(record);
    assert!(!path.exists());
    response.assert_async().await;
}
