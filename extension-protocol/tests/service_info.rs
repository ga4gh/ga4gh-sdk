use ga4gh_extension_protocol::service_info::{decode_reply, Artifact, Reply};
use serde::Serialize;
use serde_json::value::RawValue;

#[test]
fn typed_results_and_borrowed_artifacts_preserve_raw_json_and_text() {
    #[derive(Serialize)]
    struct Result<'a> {
        opaque: &'a RawValue,
    }
    let raw =
        r#"{ "large":18446744073709551616012345, "decimal":1.2300, "small":1e-400, "huge":1e400 }"#;
    let content = "opaque text: \"quoted\"\n雪\u{0000}";
    let encoded = Reply {
        result: Result {
            opaque: serde_json::from_str(raw).unwrap(),
        },
        artifacts: vec![Artifact {
            name: "observation".into(),
            media_type: "text/plain".into(),
            content: content.into(),
        }],
    }
    .encode()
    .unwrap();
    let decoded = decode_reply::<16>(&encoded).unwrap();
    assert_eq!(decoded.result.get(), format!(r#"{{"opaque":{raw}}}"#));
    assert_eq!(decoded.artifacts[0].name, "observation");
    assert_eq!(decoded.artifacts[0].media_type, "text/plain");
    assert_eq!(decoded.artifacts[0].content, content);
}

#[test]
fn empty_artifacts_are_omitted_and_results_accept_every_json_kind() {
    let reply: Reply<'_, _> = Reply {
        result: (),
        artifacts: vec![],
    };
    assert_eq!(reply.encode().unwrap(), br#"{"result":null}"#);
    for raw in ["null", "true", "1.00", "1e400", r#""text""#, "[]", "{ }"] {
        for suffix in ["", r#", "artifacts":[]"#] {
            let decoded =
                decode_reply::<0>(format!(r#"{{"result":{raw}{suffix}}}"#).as_bytes()).unwrap();
            assert_eq!(decoded.result.get(), raw);
            assert!(decoded.artifacts.is_empty());
        }
    }
}

#[test]
fn envelopes_and_artifacts_reject_ambiguity_and_invalid_fields() {
    for invalid in [
        "{}",
        "[]",
        "null",
        r#"{"result":null,"result":0}"#,
        r#"{"result":null,"extra":0}"#,
        r#"{"result":null,"artifacts":[],"artifacts":[]}"#,
        r#"{"result":null,"artifacts":null}"#,
        r#"{"result":null,"artifacts":{}}"#,
        r#"{"result":null} {}"#,
    ] {
        assert!(decode_reply::<16>(invalid.as_bytes()).is_err(), "{invalid}");
    }
    for invalid in [
        "null",
        "{}",
        r#"{"name":"a","media_type":"b"}"#,
        r#"{"name":"a","media_type":"b","content":null}"#,
        r#"{"name":0,"media_type":"b","content":"c"}"#,
        r#"{"name":"a","media_type":false,"content":"c"}"#,
        r#"{"name":"a","media_type":"b","content":"c","extra":0}"#,
        r#"{"name":"a","name":"b","media_type":"b","content":"c"}"#,
        r#"{"name":"a","media_type":"b","media_type":"d","content":"c"}"#,
        r#"{"name":"a","media_type":"b","content":"c","content":"d"}"#,
    ] {
        let envelope = format!(r#"{{"result":null,"artifacts":[{invalid}]}}"#);
        assert!(
            decode_reply::<16>(envelope.as_bytes()).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn artifact_limit_is_checked_before_decoding_the_excess_element() {
    let artifact = r#"{"name":"a","media_type":"b","content":"c"}"#;
    for count in [0, 1, 16] {
        let list = vec![artifact; count].join(",");
        let envelope = format!(r#"{{"result":null,"artifacts":[{list}]}}"#);
        assert_eq!(
            decode_reply::<16>(envelope.as_bytes())
                .unwrap()
                .artifacts
                .len(),
            count
        );
    }
    let prefix = vec![artifact; 16].join(",");
    // Neither null nor an unterminated string can decode as an artifact. A count
    // error proves the seventeenth element's fields were never decoded.
    for extra in ["null]}", r#"{"content":"unterminated"#] {
        let envelope = format!(r#"{{"result":null,"artifacts":[{prefix},{extra}"#);
        let error = decode_reply::<16>(envelope.as_bytes()).err().unwrap();
        assert!(error
            .to_string()
            .contains("Too many Service Info observer artifacts"));
    }
    let envelope = format!(r#"{{"result":null,"artifacts":[{artifact}]}}"#);
    assert!(decode_reply::<0>(envelope.as_bytes()).is_err());
    assert_eq!(
        decode_reply::<1>(envelope.as_bytes())
            .unwrap()
            .artifacts
            .len(),
        1
    );
}

#[test]
fn default_typed_float_encoding_documents_json_null_normalization() {
    let reply = Reply {
        result: [f64::NAN, f64::INFINITY, f64::NEG_INFINITY],
        artifacts: vec![],
    };
    assert_eq!(reply.encode().unwrap(), br#"{"result":[null,null,null]}"#);
}
