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
    fn probe(&self, spec: ProbeSpec) -> impl Probe;
    fn deliver(&self, target: &Wake, event: &Event) -> impl Future<Output = Result<()>> + Send;
}
async fn run_sample(db: Db, runtime: impl Runtime, id: &str, j: Job, deadline: i64) -> Result<()> {
    let c = Condition::parse(&j.condition)?;
    let p = runtime.probe(j.probe.clone());
    let budget = j.sample_timeout.min(deadline.saturating_sub(now())).max(1);
    match tokio::time::timeout(Duration::from_millis(budget as u64), p.sample()).await {
        Ok(Ok(o)) => db.lock().unwrap().sample(id, &j, &c, Some(&o)),
        Ok(Err(ProbeError::TargetLost(_))) => {
            let mut store = db.lock().unwrap();
            store.finish(
                id,
                if now() >= deadline {
                    "timed_out"
                } else {
                    "error"
                },
            )?;
            Ok(())
        }
        _ => db.lock().unwrap().sample(id, &j, &c, None),
    }
}
pub async fn schedule(db: Db, runtime: impl Runtime, wake: Arc<Notify>) -> Result<()> {
    let mut power = Assertions::default();
    let mut samples = JoinSet::new();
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
                let runtime = runtime.clone();
                let spec = store.spec(&id)?;
                samples.spawn(async move {
                    let r = tokio::select! {
                         result = run_sample(db,runtime,&id,spec,deadline) => result,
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
                    let success = runtime.deliver(&w, &d.event).await.is_ok();
                    let r = db.lock().unwrap().acknowledge(&d, success);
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
