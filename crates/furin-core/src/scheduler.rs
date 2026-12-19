//! Deadline-aware scheduling and at-least-once delivery for a single daemon owner.
use crate::{
    condition::Condition, now, power::Assertions, store::Store, Event, Job, Probe, ProbeError,
    ProbeSpec, Wake,
};
use anyhow::{Context, Result};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{oneshot, Notify},
    task::JoinSet,
};
pub type Db = Arc<Mutex<Store>>;
pub trait Runtime: Clone + Send + Sync + 'static {
    fn probe(&self, spec: ProbeSpec) -> impl Probe + 'static;
    fn deliver(&self, target: &Wake, event: &Event) -> impl Future<Output = Result<()>> + Send;
}
async fn run_sample(db: Db, p: Arc<dyn Probe>, id: &str, j: Job, deadline: i64) -> Result<()> {
    let c = Condition::parse(&j.condition)?;

    let budget = j.sample_timeout.min(deadline.saturating_sub(now())).max(1);
    match tokio::time::timeout(Duration::from_millis(budget as u64), p.sample()).await {
        Ok(Ok(o)) => db.lock().unwrap().sample(id, &j, &c, Some(&o)),
        Ok(Err(ProbeError::Blocked(reason))) => db.lock().unwrap().suspend(id, &reason),
        Ok(Err(error @ (ProbeError::AuthExpired(_) | ProbeError::TargetLost(_)))) => {
            let mut store = db.lock().unwrap();
            let kind = if now() >= deadline {
                "timed_out"
            } else {
                "error"
            };
            let reason = match error {
                ProbeError::AuthExpired(_) => "auth_expired",
                _ => "target_lost",
            };
            store.finish_with(id, kind, serde_json::json!({ "reason": reason }))?;
            Ok(())
        }
        _ => db.lock().unwrap().sample(id, &j, &c, None),
    }
}
pub async fn schedule(db: Db, runtime: impl Runtime, wake: Arc<Notify>) -> Result<()> {
    let mut power = Assertions::default();
    let mut samples = JoinSet::new();
    let mut probes: HashMap<String, Arc<dyn Probe>> = HashMap::new();
    let mut sends = JoinSet::new();
    let mut active: HashMap<String, Option<oneshot::Sender<()>>> = HashMap::new();
    let mut sending = HashSet::new();
    let mut pause = Duration::ZERO;
    loop {
        tokio::select! { _ = tokio::time::sleep(pause) => {}, _ = wake.notified() => {} }
        while let Some(done) = samples.try_join_next() {
            let (id, r) = done?;
            active.remove(&id);
            r?;
        }
        while let Some(done) = sends.try_join_next() {
            let (key, r) = done?;
            sending.remove(&key);
            r?;
        }
        let mut store = db.lock().unwrap();
        let t = now();
        store.expire(t)?;
        power.set(store.power()?)?;
        for id in probes.keys().cloned().collect::<Vec<_>>() {
            if !store.running(&id)? {
                probes.remove(&id);
            }
        }
        for (id, stop) in &mut active {
            if !store.running(id)? {
                if let Some(stop) = stop.take() {
                    let _ = stop.send(());
                }
            }
        }
        for (id, deadline) in store.due(t, 64)? {
            if active.len() >= 16 {
                break;
            }
            if !active.contains_key(&id) {
                let (stop, cancelled) = oneshot::channel();
                active.insert(id.clone(), Some(stop));
                let db = db.clone();
                let spec = store.spec(&id)?;
                let probe = probes
                    .entry(id.clone())
                    .or_insert_with(|| Arc::new(runtime.probe(spec.probe.clone())))
                    .clone();
                samples.spawn(async move {
                    let r = tokio::select! {
                         result = run_sample(db,probe,&id,spec,deadline) => result,
                         _ = cancelled => Ok(()),
                    };
                    (id, r)
                });
            }
        }
        for mut d in store.deliveries(t, 64)? {
            if sending.len() >= 8 {
                break;
            }
            let key = (d.event.event_id.clone(), d.target);
            if sending.insert(key.clone()) {
                let spec = store.spec(&d.event.job)?;
                d.event.context = spec.context;
                d.event.condition = Some(spec.condition);
                let w = spec
                    .wake
                    .get(d.target)
                    .cloned()
                    .context("missing delivery target")?;
                let db = db.clone();
                let runtime = runtime.clone();
                sends.spawn(async move {
                    let r = dispatch(&db, &runtime, &w, &mut d).await;
                    (key, r)
                });
            }
        }
        pause = if active.is_empty() && sending.is_empty() {
            store.next_delay(t)?
        } else {
            Duration::from_millis(50)
        };
    }
}

// Persist each transition before dispatching the next stage. Notification retries
// can then survive a daemon restart without launching the headless agent again.
async fn dispatch(
    db: &Db,
    runtime: &impl Runtime,
    w: &Wake,
    d: &mut crate::store::Delivery,
) -> Result<()> {
    let Wake::Live {
        primary,
        fallback_wake,
    } = w
    else {
        let ok = runtime.deliver(w, &d.event).await.is_ok();
        return db.lock().unwrap().acknowledge(d, ok);
    };
    let target = match d.stage.as_str() {
        "primary" => primary.as_ref(),
        "fallback" => fallback_wake.as_ref(),
        "notify" => {
            d.event.kind = "resumed".into();
            &Wake::Notify
        }
        _ => anyhow::bail!("invalid delivery stage"),
    };
    let ok = runtime.deliver(target, &d.event).await.is_ok();
    let mut store = db.lock().unwrap();
    match (d.stage.as_str(), ok, target) {
        ("primary", false, _) => store.advance_delivery(d, "fallback"),
        ("fallback", true, Wake::Agent { .. }) => store.advance_delivery(d, "notify"),
        _ => store.acknowledge(d, ok),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Power, Sample};
    use serde_json::json;

    #[derive(Clone, Default)]
    struct Receiver(Arc<Mutex<Vec<String>>>);
    impl Probe for Receiver {
        fn sample(&self) -> Sample<'_> {
            unreachable!()
        }
    }
    impl Runtime for Receiver {
        fn probe(&self, _: ProbeSpec) -> impl Probe + 'static {
            self.clone()
        }
        async fn deliver(&self, target: &Wake, event: &Event) -> Result<()> {
            let mut calls = self.0.lock().unwrap();
            let phase = match target {
                Wake::Wezterm { .. } => "live",
                Wake::Agent { .. } => "agent",
                Wake::Notify => {
                    assert_eq!(event.kind, "resumed");
                    "notice"
                }
                _ => unreachable!(),
            };
            calls.push(phase.into());
            anyhow::ensure!(
                phase != "live" && !(phase == "notice" && calls.len() == 3),
                "delivery unavailable"
            );
            Ok(())
        }
    }

    #[tokio::test]
    async fn closed_pane_resumes_once_across_notification_retry_and_restart() {
        let root = tempfile::tempdir().unwrap();
        let wake = Wake::Live {
            primary: Box::new(Wake::Wezterm {
                pane: "2".into(),
                socket: None,
            }),
            fallback_wake: Box::new(Wake::Agent {
                program: "pi".into(),
                session: "example.jsonl".into(),
                cwd: root.path().into(),
            }),
        };
        let job = Job {
            context: None,
            probe: ProbeSpec::Fs {
                path: root.path().into(),
                content: false,
            },
            condition: "exists()".into(),
            interval: 100,
            jitter_pct: 0,
            timeout: 60_000,
            sample_timeout: 1000,
            confirm: 1,
            repeat: false,
            cooldown: 0,
            wake: vec![wake.clone()],
            power: Power::None,
        };
        let mut store = Store::open(root.path()).unwrap();
        let id = store.add(&job).unwrap();
        store.finish_with(&id, "matched", json!({})).unwrap();
        drop(store);
        let runtime = Receiver::default();
        for stage in ["primary", "fallback", "notify", "notify"] {
            let store = Store::open(root.path()).unwrap();
            let mut delivery = store.deliveries(now() + 60_000, 1).unwrap().pop().unwrap();
            assert_eq!(delivery.stage, stage);
            dispatch(&Arc::new(Mutex::new(store)), &runtime, &wake, &mut delivery)
                .await
                .unwrap();
        }
        assert_eq!(
            *runtime.0.lock().unwrap(),
            ["live", "agent", "notice", "notice"]
        );
        assert!(Store::open(root.path())
            .unwrap()
            .deliveries(now() + 60_000, 1)
            .unwrap()
            .is_empty());
    }
}
