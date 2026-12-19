use furin_core::{Probe, ProbeSpec};
use furin_probes::{client, validate, TierOne};
use serde_json::json;
use tiny_http::{Header, Response, Server};

#[tokio::test]
async fn get_preserves_status_and_projects_jsonpath() {
    let server = Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr());
    let marker = furin_core::id("test");
    let expected = marker.clone();
    let thread = std::thread::spawn(move || {
        let req = server.recv().unwrap();
        assert_eq!(req.method().as_str(), "GET");
        assert!(req
            .headers()
            .iter()
            .any(|h| h.field.equiv("Cookie") && h.value.as_str() == expected));
        let response = json!({"steps":[1,2],"echo":expected});
        req.respond(
            Response::from_string(response.to_string())
                .with_status_code(202)
                .with_header(Header::from_bytes("Set-Cookie", expected.as_bytes()).unwrap()),
        )
        .unwrap();
    });
    let spec = ProbeSpec::Http {
        url,
        method: "GET".into(),
        headers: vec![("Cookie".into(), marker.clone())],
        body: None,
        path: Some("$.steps[*]".into()),
    };
    let o = TierOne {
        spec,
        http: client().unwrap(),
    }
    .sample()
    .await
    .unwrap();
    thread.join().unwrap();
    assert_eq!(o.value["json"], json!([1, 2]));
    assert_eq!(o.value["status"], 202);
    assert!(!serde_json::to_string(&o).unwrap().contains(&marker));
}
#[tokio::test]
async fn file_content_and_disappearance_change_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("status");
    let p = TierOne {
        spec: ProbeSpec::Fs {
            path: path.clone(),
            content: true,
        },
        http: client().unwrap(),
    };
    std::fs::write(&path, [0xff]).unwrap();
    let a = p.sample().await.unwrap();
    std::fs::write(&path, [0xfe]).unwrap();
    let b = p.sample().await.unwrap();
    assert_ne!(a.value["content_hash"], b.value["content_hash"]);
    std::fs::remove_file(path).unwrap();
    assert_eq!(p.sample().await.unwrap().value["exists"], false);
}
#[test]
fn invalid_selectors_and_mutating_http_methods_are_rejected() {
    assert!(validate(&ProbeSpec::Proc {
        pid: Some(0),
        name: None
    })
    .is_err());
    assert!(validate(&ProbeSpec::Http {
        url: "http://127.0.0.1".into(),
        method: "DELETE".into(),
        headers: vec![],
        path: None,
        body: None
    })
    .is_err());
}
