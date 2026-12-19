use furin_core::{
    condition::Condition, now, store::Store, Job, Observation, Power, ProbeSpec, Wake,
};
use serde_json::json;
use tempfile::tempdir;
fn job() -> Job {
    Job {
        context: None,
        probe: ProbeSpec::Fs {
            path: "/tmp".into(),
            content: false,
        },
        condition: "exists()".into(),
        interval: 20,
        jitter_pct: 0,
        timeout: 60_000,
        sample_timeout: 1000,
        confirm: 1,
        repeat: false,
        cooldown: 0,
        power: Power::System,
        wake: vec![Wake::Notify],
    }
}
#[test]
fn recovery_and_outbox_share_transaction() {
    let root = tempdir().unwrap();
    let mut s = Store::open(root.path()).unwrap();
    let spec = job();
    let id = s.add(&spec).unwrap();
    drop(s);
    let mut s = Store::open(root.path()).unwrap();
    assert_eq!(s.power().unwrap(), Power::System);
    let c = Condition::parse(&spec.condition).unwrap();
    let o = Observation::new(json!({"exists":true}), None);
    s.sample(&id, &spec, &c, Some(&o)).unwrap();
    s.sample(&id, &spec, &c, Some(&o)).unwrap();
    drop(s);
    let mut s = Store::open(root.path()).unwrap();
    assert_eq!(s.get(&id).unwrap()["state"], "matched");
    assert_eq!(s.power().unwrap(), Power::None);
    let mut d = s.deliveries(now(), 8).unwrap();
    assert_eq!(d.len(), 1);
    let d = d.pop().unwrap();
    s.acknowledge(&d, false).unwrap();
    assert!(s.deliveries(now(), 8).unwrap().is_empty());
    assert_eq!(s.purge().unwrap(), 0);
    let next = s.deliveries(now() + 1000, 8).unwrap().pop().unwrap();
    assert_eq!(next.event.event_id, d.event.event_id);
    s.acknowledge(&next, true).unwrap();
    assert_eq!(s.purge().unwrap(), 1);
    assert!(s.list().unwrap().is_empty());
}
#[test]
fn history_is_bounded_and_late_samples_do_not_resurrect_cancelled_jobs() {
    let root = tempdir().unwrap();
    let mut s = Store::open(root.path()).unwrap();
    let spec = job();
    let id = s.add(&spec).unwrap();
    let c = Condition::parse("gone()").unwrap();
    let o = Observation::new(json!({"exists":true}), None);
    for _ in 0..208 {
        s.sample(&id, &spec, &c, Some(&o)).unwrap();
    }
    assert_eq!(
        s.logs(&id).unwrap()["observations"]
            .as_array()
            .unwrap()
            .len(),
        200
    );
    assert!(s.finish(&id, "cancelled").unwrap());
    assert!(!s.finish(&id, "cancelled").unwrap());
    s.sample(&id, &spec, &c, Some(&o)).unwrap();
    assert_eq!(s.logs(&id).unwrap()["events"].as_array().unwrap().len(), 1);
}
#[test]
fn spec_is_authenticated_and_private() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let root = tempdir().unwrap();
    let mut s = Store::open(root.path()).unwrap();
    let mut spec = job();
    let marker = furin_core::id("test");
    spec.probe = ProbeSpec::Http {
        url: "http://127.0.0.1".into(),
        headers: vec![("Cookie".into(), marker.clone())],
        method: "GET".into(),
        body: None,
        path: None,
    };
    let id = s.add(&spec).unwrap();
    let p = root.path().join("specs").join(&id);
    let mut data = fs::read(&p).unwrap();
    assert!(!data.windows(marker.len()).any(|w| w == marker.as_bytes()));
    assert_eq!(
        fs::metadata(&p).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(matches!(s.spec(&id).unwrap().probe, ProbeSpec::Http { .. }));
    data[20] ^= 1;
    fs::write(p, data).unwrap();
    assert!(s.spec(&id).is_err());
}

#[test]
fn delivery_insert_failure_rolls_back_match_and_observation() {
    let root = tempdir().unwrap();
    let mut s = Store::open(root.path()).unwrap();
    let spec = job();
    let id = s.add(&spec).unwrap();
    let db = rusqlite::Connection::open(root.path().join("state.db")).unwrap();
    db.execute_batch("CREATE TRIGGER interrupt_delivery BEFORE INSERT ON deliveries BEGIN SELECT RAISE(ABORT,'test rollback'); END").unwrap();
    let c = Condition::parse(&spec.condition).unwrap();
    let o = Observation::new(json!({"exists":true}), None);
    assert!(s.sample(&id, &spec, &c, Some(&o)).is_err());
    assert_eq!(s.get(&id).unwrap()["state"], "running");
    let log = s.logs(&id).unwrap();
    for field in ["observations", "events", "deliveries"] {
        assert!(log[field].as_array().unwrap().is_empty());
    }
    db.execute_batch("DROP TRIGGER interrupt_delivery").unwrap();
    s.sample(&id, &spec, &c, Some(&o)).unwrap();
    assert_eq!(s.get(&id).unwrap()["event"]["kind"], "matched");
}

#[test]
fn browser_artifact_survives_restart_only_for_pending_deliveries() {
    use furin_core::{BrowserRead, TabTarget};
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let mut spec = job();
    spec.probe = ProbeSpec::Browser {
        tab: TabTarget {
            cdp: None,
            target_id: Some("tab".into()),
            url_match: None,
        },
        read: BrowserRead::Fetch("/api/status".into()),
    };
    spec.confirm = 1;
    spec.condition = "json($.state) == \"READY\"".into();
    spec.wake = vec![Wake::Notify, Wake::Notify];
    let id = store.add(&spec).unwrap();
    let observation = Observation::new(
        json!({"json":{"state":"READY","artifact":"example-1.dmg","cookie":"private-example"}}),
        None,
    );
    store
        .sample(
            &id,
            &spec,
            &Condition::parse(&spec.condition).unwrap(),
            Some(&observation),
        )
        .unwrap();
    drop(store);
    let mut store = Store::open(root.path()).unwrap();
    let deliveries = store.deliveries(now() + 1, 2).unwrap();
    assert_eq!(deliveries.len(), 2);
    assert_eq!(
        deliveries[0].event.result["value"]["json"],
        json!({"artifact":"example-1.dmg"})
    );
    assert!(!store.logs(&id).unwrap().to_string().contains("example"));
    store.acknowledge(&deliveries[0], true).unwrap();
    assert_eq!(
        store.deliveries(now() + 1, 2).unwrap()[0].event.result["value"]["json"]["artifact"],
        "example-1.dmg"
    );
    store.acknowledge(&deliveries[1], true).unwrap();
    let db = rusqlite::Connection::open(root.path().join("state.db")).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM wake_values", [], |r| r
            .get::<_, i32>(0))
            .unwrap(),
        0
    );
}
