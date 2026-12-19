use crate::{
    condition::{Condition, History},
    id, now, Event, Job, Observation, Power,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

fn sample_delay(interval: i64, jitter_pct: u8, failures: u32) -> i64 {
    let backoff = interval
        .saturating_mul(1 << failures.min(8))
        .min(interval.max(60_000));
    if jitter_pct == 0 {
        return backoff;
    }
    let random = ulid::Ulid::new().random() as u64;
    let offset = (random % 201) as i64 - 100;
    (i128::from(backoff) * (10_000 + i128::from(jitter_pct) * i128::from(offset)) / 10_000)
        .clamp(1, i128::from(i64::MAX)) as i64
}
// Browser responses may contain credentials. Only pass a build artifact basename to a wake;
// paths, URLs, arbitrary response bodies and headers stay out of durable events and logs.
fn browser_build_result(probe: &crate::ProbeSpec, sample: &Observation) -> Option<Value> {
    if !matches!(
        probe,
        crate::ProbeSpec::Browser {
            read: crate::BrowserRead::Fetch(_),
            ..
        }
    ) {
        return None;
    }
    let name = sample.value.get("json")?.get("artifact")?.as_str()?;
    if name.is_empty()
        || name.len() > 255
        || name.starts_with('.')
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b" ._+-()".contains(&c))
    {
        return None;
    }
    Some(json!({"artifact":name}))
}

pub struct Store {
    db: Connection,
    vault: crate::vault::Vault,
    dir: PathBuf,
}
pub struct Delivery {
    pub event: Event,
    pub target: usize,
    pub attempts: i64,
    pub stage: String,
}
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let dir = root.join("specs");
        fs::create_dir_all(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let db = Connection::open(root.join("state.db"))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;
 CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,kind TEXT NOT NULL,state TEXT NOT NULL,created INTEGER NOT NULL,deadline INTEGER NOT NULL,next INTEGER NOT NULL,power INTEGER NOT NULL,history TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS due_jobs ON jobs(state,next);
 CREATE TABLE IF NOT EXISTS observations(seq INTEGER PRIMARY KEY,job TEXT NOT NULL REFERENCES jobs ON DELETE CASCADE,sample TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS job_samples ON observations(job,seq);
 CREATE TABLE IF NOT EXISTS events(id TEXT PRIMARY KEY,job TEXT NOT NULL REFERENCES jobs ON DELETE CASCADE,payload TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS deliveries(event TEXT NOT NULL REFERENCES events ON DELETE CASCADE,target INTEGER NOT NULL,attempts INTEGER NOT NULL DEFAULT 0,next INTEGER NOT NULL,done INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(event,target));
 CREATE TABLE IF NOT EXISTS wake_values(event TEXT PRIMARY KEY REFERENCES events ON DELETE CASCADE,cipher BLOB NOT NULL);
 CREATE INDEX IF NOT EXISTS pending_delivery ON deliveries(done,next);")?;
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('deliveries') WHERE name='stage')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            db.execute(
                "ALTER TABLE deliveries ADD COLUMN stage TEXT NOT NULL DEFAULT 'primary'",
                [],
            )?;
        }
        let vault = crate::vault::Vault::open(root)?;
        let store = Self { db, dir, vault };
        // Clean interrupted creates and purges after obtaining the daemon's exclusive lock.
        for entry in fs::read_dir(&store.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some(name) = name.to_str().filter(|s| s.starts_with("w_")) {
                if !store.db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=?)",
                    [name],
                    |r| r.get::<_, bool>(0),
                )? {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(store)
    }
    pub fn add(&mut self, spec: &Job) -> Result<String> {
        spec.validate()?;
        let job = id("w");
        let path = self.dir.join(&job);
        // Opaque operator-supplied URLs, arguments and headers are private to this sidecar.
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        let insert = (|| -> Result<()> {
            file.write_all(&self.vault.seal(&job, serde_json::to_vec(spec)?)?)?;
            file.flush()?;
            file.sync_all()?;
            fs::File::open(&self.dir)?.sync_all()?;
            let t = now();
            self.db.execute(
                "INSERT INTO jobs VALUES(?,?,'running',?,?,?,?,?)",
                params![
                    job,
                    spec.probe.kind(),
                    t,
                    t + spec.timeout,
                    t,
                    spec.power as i32,
                    serde_json::to_string(&History::default())?
                ],
            )?;
            Ok(())
        })();
        if insert.is_err() {
            fs::remove_file(path)?;
        }
        insert?;
        Ok(job)
    }
    pub fn spec(&self, job: &str) -> Result<Job> {
        ensure!(
            job.starts_with("w_")
                && job.len() == 28
                && job[2..].bytes().all(|b| b.is_ascii_alphanumeric()),
            "invalid job id"
        );
        self.vault.read(job, &mut fs::read(self.dir.join(job))?)
    }
    pub fn due(&self, t: i64, limit: usize) -> Result<Vec<(String, i64)>> {
        let mut q=self.db.prepare("SELECT id,deadline FROM jobs WHERE state IN ('running','suspended') AND next<=? ORDER BY next,id LIMIT ?")?;
        let rows = q.query_map(params![t, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn expire(&mut self, t: i64) -> Result<()> {
        let ids = {
            let mut q = self.db.prepare(
                "SELECT id FROM jobs WHERE state IN ('running','suspended') AND deadline<=?",
            )?;
            let rows = q.query_map([t], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        for id in ids {
            self.finish(&id, "timed_out")?;
        }
        Ok(())
    }
    pub fn next_delay(&self, t: i64) -> Result<std::time::Duration> {
        let at:Option<i64>=self.db.query_row("SELECT min(at) FROM (SELECT min(min(next,deadline)) AS at FROM jobs WHERE state IN ('running','suspended') UNION ALL SELECT min(next) FROM deliveries WHERE done=0)",[],|r|r.get(0))?;
        Ok(std::time::Duration::from_millis(
            at.map_or(60_000, |at| at.saturating_sub(t).clamp(1, 60_000)) as u64,
        ))
    }
    pub fn power(&self) -> Result<Power> {
        let p: i32 = self.db.query_row(
            "SELECT COALESCE(MAX(power),0) FROM jobs WHERE state IN ('running','suspended')",
            [],
            |r| r.get(0),
        )?;
        Ok(match p {
            2 => Power::Display,
            1 => Power::System,
            _ => Power::None,
        })
    }
    fn event(tx: &Transaction, job: &str, spec: &Job, kind: &str, result: Value) -> Result<String> {
        let event = Event {
            context: None,
            condition: None,
            schema: "furin.event/v1".into(),
            event_id: id("e"),
            job: job.into(),
            probe: spec.probe.kind().into(),
            kind: kind.into(),
            result,
            created_at: now(),
            untrusted: true,
        };
        tx.execute(
            "INSERT INTO events VALUES(?,?,?)",
            params![event.event_id, job, serde_json::to_string(&event)?],
        )?;
        for i in 0..spec.wake.len() {
            tx.execute(
                "INSERT INTO deliveries(event,target,next) VALUES(?,?,?)",
                params![event.event_id, i as i64, event.created_at],
            )?;
        }
        Ok(event.event_id)
    }
    pub fn running(&self, job: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=? AND state IN ('running','suspended'))",
            [job],
            |r| r.get(0),
        )?)
    }
    pub fn suspend(&mut self, job: &str, reason: &crate::BlockReason) -> Result<()> {
        self.db.execute("UPDATE jobs SET state='suspended',next=min(deadline,?),history=json_set(history,'$.consecutive',0,'$.last','','$.since',0,'$.baseline','','$.blocked_reason',?) WHERE id=? AND state IN ('running','suspended')",params![now()+250,reason.code(),job])?;
        Ok(())
    }
    pub fn finish(&mut self, job: &str, kind: &str) -> Result<bool> {
        self.finish_with(job, kind, Value::Null)
    }
    pub fn finish_with(&mut self, job: &str, kind: &str, result: Value) -> Result<bool> {
        if !self.running(job)? {
            return Ok(false);
        }
        let spec = self.spec(job)?;
        let tx = self.db.transaction()?;
        let state = if kind == "error" { "failed" } else { kind };
        let changed = tx.execute(
            "UPDATE jobs SET state=? WHERE id=? AND state IN ('running','suspended')",
            params![state, job],
        )? > 0;
        if changed {
            Self::event(&tx, job, &spec, kind, result)?;
        }
        tx.commit()?;
        Ok(changed)
    }
    pub fn sample(
        &mut self,
        job: &str,
        spec: &Job,
        c: &Condition,
        obs: Option<&Observation>,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT history,deadline FROM jobs WHERE id=? AND state IN ('running','suspended')",
                [job],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((history, deadline)) = row else {
            return Ok(());
        };
        let t = now();
        let mut h: History = serde_json::from_str(&history)?;
        let mut state = "running";
        if t >= deadline {
            state = "timed_out";
            Self::event(&tx, job, spec, state, Value::Null)?;
        } else if let Some(o) = obs {
            h.failures = 0;
            let summary = o.summary();
            tx.execute(
                "INSERT INTO observations(job,sample) VALUES(?,?)",
                params![job, summary.to_string()],
            )?;
            tx.execute("DELETE FROM observations WHERE job=?1 AND seq <= (SELECT seq FROM observations WHERE job=?1 ORDER BY seq DESC LIMIT 1 OFFSET 200)",[job])?;
            if h.observe(c, o, spec.confirm, spec.cooldown) {
                let event = Self::event(&tx, job, spec, "matched", summary)?;
                if !spec.wake.is_empty() {
                    if let Some(value) = browser_build_result(&spec.probe, o) {
                        let cipher = self.vault.seal(&event, serde_json::to_vec(&value)?)?;
                        tx.execute(
                            "INSERT INTO wake_values(event,cipher) VALUES(?,?)",
                            params![event, cipher],
                        )?;
                    }
                }
                if !spec.repeat {
                    state = "matched";
                }
            }
        } else {
            h.failures = h.failures.saturating_add(1);
            h.consecutive = 0;
            h.last.clear();
        }
        let delay = sample_delay(spec.interval, spec.jitter_pct, h.failures);
        tx.execute(
            "UPDATE jobs SET state=?,next=?,history=? WHERE id=?",
            params![
                state,
                t.saturating_add(delay).min(deadline),
                serde_json::to_string(&h)?,
                job
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn list(&self) -> Result<Vec<Value>> {
        let mut q = self
            .db
            .prepare("SELECT id,state,kind,created,deadline,json_extract(history,'$.blocked_reason') FROM jobs ORDER BY created,id")?;
        let rows = q.query_map([], Self::view)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    fn view(r: &rusqlite::Row) -> rusqlite::Result<Value> {
        Ok(
            json!({"id":r.get::<_,String>(0)?,"state":r.get::<_,String>(1)?,"probe":r.get::<_,String>(2)?,"blocked_reason":r.get::<_,Option<String>>(5)?,"created_at":r.get::<_,i64>(3)?,"deadline":r.get::<_,i64>(4)?}),
        )
    }
    /// A transient same-user view. Conditions stay in encrypted job specs on disk.
    pub fn status(&self) -> Result<Value> {
        let mut query = self.db.prepare(
            "SELECT id,state,kind,created,deadline,json_extract(history,'$.blocked_reason')
             FROM jobs WHERE state IN ('running','suspended') ORDER BY deadline,id",
        )?;
        let mut jobs = Vec::new();
        for row in query.query_map([], Self::view)? {
            let mut job = row?;
            let id = job["id"].as_str().context("missing job id")?;
            let spec = self.spec(id)?;
            job["condition"] = json!(spec.condition.chars().take(160).collect::<String>());
            job["target"] = json!(spec.probe.display_target());
            jobs.push(job);
        }
        let mut recent = self.db.prepare(
            "SELECT id,job,kind,time FROM (
             SELECT id,job,json_extract(payload,'$.kind') kind,json_extract(payload,'$.created_at') time FROM
               (SELECT id,job,payload FROM events ORDER BY rowid DESC LIMIT 6)
             UNION ALL
             SELECT 'sample-' || seq,job,'observation',json_extract(sample,'$.at') FROM
               (SELECT seq,job,sample FROM observations ORDER BY seq DESC LIMIT 6)
             ) ORDER BY time DESC, id LIMIT 6",
        )?;
        let mut activity = recent
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "job": r.get::<_, String>(1)?,
                    "kind": r.get::<_, String>(2)?,
                    "time": r.get::<_, i64>(3)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for row in &mut activity {
            if let Some(id) = row["job"].as_str() {
                let spec = self.spec(id)?;
                row["target"] = json!(spec.probe.display_target());
                row["summary"] = json!(spec.probe.kind());
            }
        }
        let matches: i64 = self.db.query_row(
            "SELECT count(*) FROM events WHERE json_extract(payload,'$.kind')='matched'",
            [],
            |r| r.get(0),
        )?;
        Ok(
            json!({"jobs":jobs,"activity":activity,"matches":matches,"pid":std::process::id(),"version":env!("CARGO_PKG_VERSION")}),
        )
    }
    pub fn get(&self, id: &str) -> Result<Value> {
        let mut view = self
            .db
            .query_row(
                "SELECT id,state,kind,created,deadline,json_extract(history,'$.blocked_reason') FROM jobs WHERE id=?",
                [id],
                Self::view,
            )
            .context("unknown job")?;
        let last: Option<String> = self
            .db
            .query_row(
                "SELECT payload FROM events WHERE job=? ORDER BY rowid DESC LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(last) = last {
            view["event"] = serde_json::from_str(&last)?;
        }
        Ok(view)
    }
    pub fn logs(&self, id: &str) -> Result<Value> {
        self.get(id)?;
        let read = |sql| -> Result<Vec<Value>> {
            let mut q = self.db.prepare(sql)?;
            let rows = q.query_map([id], |r| r.get::<_, String>(0))?;
            rows.map(|s| Ok(serde_json::from_str(&s?)?)).collect()
        };
        let mut q=self.db.prepare("SELECT d.event,d.target,d.done,d.attempts,d.stage FROM deliveries d JOIN events e ON e.id=d.event WHERE e.job=? ORDER BY e.rowid,d.target")?;
        let deliveries=q.query_map([id],|r|Ok(json!({"event_id":r.get::<_,String>(0)?,"target":r.get::<_,usize>(1)?,"delivered":r.get::<_,bool>(2)?,"attempts":r.get::<_,i64>(3)?,"stage":r.get::<_,String>(4)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(
            json!({"observations":read("SELECT sample FROM observations WHERE job=? ORDER BY seq")?,"events":read("SELECT payload FROM events WHERE job=? ORDER BY rowid")?,"deliveries":deliveries}),
        )
    }
    pub fn deliveries(&self, t: i64, limit: usize) -> Result<Vec<Delivery>> {
        let mut q=self.db.prepare("SELECT e.payload,d.target,d.attempts,v.cipher,d.stage FROM deliveries d JOIN events e ON e.id=d.event LEFT JOIN wake_values v ON v.event=e.id WHERE done=0 AND next<=? ORDER BY next,d.rowid LIMIT ?")?;
        let rows = q.query_map(params![t, limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, Option<Vec<u8>>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        rows.map(|r| {
            let (e, target, attempts, cipher, stage) = r?;
            let mut event: Event = serde_json::from_str(&e)?;
            if let Some(mut bytes) = cipher {
                event.result["value"]["json"] = self.vault.read(&event.event_id, &mut bytes)?;
            }
            Ok(Delivery {
                event,
                target,
                attempts,
                stage,
            })
        })
        .collect()
    }
    pub fn advance_delivery(&mut self, d: &Delivery, stage: &str) -> Result<()> {
        self.db.execute("UPDATE deliveries SET stage=?,next=?,attempts=attempts+1 WHERE event=? AND target=? AND stage=? AND done=0",params![stage,now(),d.event.event_id,d.target,d.stage])?;
        Ok(())
    }
    pub fn acknowledge(&mut self, d: &Delivery, success: bool) -> Result<()> {
        let backoff = 250i64 * (1 << d.attempts.clamp(0, 10));
        let tx = self.db.transaction()?;
        tx.execute(
            "UPDATE deliveries SET done=?,next=?,attempts=attempts+1 WHERE event=? AND target=?",
            params![success, now() + backoff, d.event.event_id, d.target],
        )?;
        if success {
            tx.execute("DELETE FROM wake_values WHERE event=?1 AND NOT EXISTS(SELECT 1 FROM deliveries WHERE event=?1 AND done=0)", [&d.event.event_id])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn purge(&mut self) -> Result<usize> {
        let tx = self.db.transaction()?;
        let ids = {
            let mut q=tx.prepare("SELECT id FROM jobs WHERE state NOT IN ('running','suspended') AND NOT EXISTS (SELECT 1 FROM events e JOIN deliveries d ON d.event=e.id WHERE e.job=jobs.id AND done=0)")?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        for id in &ids {
            tx.execute("DELETE FROM jobs WHERE id=?", [id])?;
        }
        tx.commit()?;
        for id in &ids {
            fs::remove_file(self.dir.join(id))?;
        }
        Ok(ids.len())
    }
}
