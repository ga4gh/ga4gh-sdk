//! A native provider's invalid plan must fail before opening a socket.
#[path = "support/connection_fixture.rs"]
mod fixture;
use ga4gh_extension_protocol::connection::{Bootstrap, Exporter, Plan};
use ga4gh_sdk::utils::{
    configuration::Configuration, connection::ConnectionError, transport::Transport,
};

#[tokio::test]
async fn invalid_native_plan_and_raw_builders_cannot_open_a_socket() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut config = Configuration::new(
        format!("https://{}/api/", listener.local_addr().unwrap())
            .parse()
            .unwrap(),
    );
    config.bearer_access_token = Some("PRIVATE-TOKEN".into());
    let directory = tempfile::tempdir().unwrap();
    let mut plan = Plan {
        exporter: Exporter {
            label: "EXPORTER-example".into(),
            context: vec![],
            length: 0,
        },
        bootstrap: Bootstrap {
            path: "connect".into(),
            body: b"opaque".to_vec(),
            content_type: "application/octet-stream".into(),
        },
        state: vec![],
        root_certificate_pem: None,
    };
    fixture::install(&mut config, directory.path(), &plan).await;
    let transport = Transport::new(&config);
    assert!(transport
        .request_builder(reqwest::Method::POST, "tasks")
        .unwrap()
        .body("PRIVATE-BODY")
        .send()
        .await
        .is_err());
    for (label, length) in [
        ("EXPORTER-example".to_owned(), 0),
        (format!("EXPORTER-{}", "x".repeat(241)), 32),
        ("EXPORTER-非ASCII".into(), 32),
        ("EXPORTER-control\0".into(), 32),
    ] {
        plan.exporter.label = label;
        plan.exporter.length = length;
        std::fs::write(
            directory.path().join("connection.plan"),
            serde_json::to_vec(&plan).unwrap(),
        )
        .unwrap();
        let error = transport
            .post("tasks", Some(serde_json::json!({"payload":"PRIVATE-BODY"})))
            .await
            .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<ConnectionError>(),
            Some(ConnectionError::Protocol)
        ));
        assert!(!format!("{error:?}").contains("PRIVATE"));
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
