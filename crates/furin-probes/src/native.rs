use furin_core::{BlockReason, Observation, ProbeError, WindowTarget};
use serde_json::{json, Value};
use std::sync::Mutex;

#[derive(Default)]
pub struct Binding {
    id: Option<u32>,
    bundle: Option<String>,
    title: Option<String>,
    misses: u8,
    hash: Option<(u64, String)>,
}
pub fn classify(e: anyhow::Error) -> ProbeError {
    match e.to_string().as_str() {
        "locked" => ProbeError::Blocked(BlockReason::Locked),
        "permission_denied" => ProbeError::Blocked(BlockReason::PermissionDenied),
        "minimized" => ProbeError::Blocked(BlockReason::Minimized),
        "offscreen" => ProbeError::Blocked(BlockReason::Offscreen),
        "auth_expired" => ProbeError::AuthExpired("login required".into()),
        "target_lost" => ProbeError::TargetLost("target unavailable".into()),
        _ => ProbeError::Transient("helper unavailable".into()),
    }
}
async fn sense(method: &str, p: Value) -> Result<Value, ProbeError> {
    furin_sense_client::sense(method, p).await.map_err(classify)
}
fn resolve(rows: &[Value], t: &WindowTarget, b: &mut Binding) -> Result<u32, ProbeError> {
    let title = t
        .title_regex
        .as_ref()
        .map(|s| regex::Regex::new(s))
        .transpose()
        .map_err(|_| ProbeError::TargetLost("invalid title pattern".into()))?;
    let bundle = t.bundle_id.as_ref().or(b.bundle.as_ref());
    let matches = |v: &&Value| {
        bundle.is_none_or(|s| v["bundle_id"] == *s)
            && title
                .as_ref()
                .is_none_or(|r| r.is_match(v["title"].as_str().unwrap_or("")))
    };
    let id = b.id.or(t.window_id);
    let candidates = rows.iter().filter(matches);
    let exact = candidates
        .clone()
        .find(|v| id.is_some() && v["window_id"].as_u64() == id.map(u64::from));
    let chosen = exact
        .or_else(|| {
            if id.is_some() && bundle.is_none() && title.is_none() {
                return None;
            }
            let mut candidates = candidates
                .filter(|v| title.is_some() || b.title.as_ref().is_none_or(|s| v["title"] == *s));
            let first = candidates.next()?;
            candidates.next().is_none().then_some(first)
        })
        .ok_or_else(|| {
            if bundle.is_some() || title.is_some() {
                ProbeError::Transient("awaiting unique replacement window".into())
            } else {
                ProbeError::TargetLost("window identity unavailable".into())
            }
        })?;
    let current = chosen["window_id"]
        .as_u64()
        .ok_or_else(|| ProbeError::Transient("window ID unavailable".into()))?
        as u32;
    b.id = Some(current);
    b.bundle = chosen["bundle_id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    b.title = chosen["title"].as_str().map(str::to_owned);
    if chosen["onscreen"] == false {
        return Err(ProbeError::Blocked(BlockReason::Offscreen));
    }
    Ok(current)
}
pub async fn sample(
    t: &WindowTarget,
    visual: bool,
    b: &Mutex<Binding>,
) -> Result<Observation, ProbeError> {
    let status = sense("status", json!({})).await?;
    if status["screen_locked"] != false {
        return Err(ProbeError::Blocked(BlockReason::Locked));
    }
    if status[if visual {
        "screen_recording"
    } else {
        "accessibility"
    }] != true
    {
        return Err(ProbeError::Blocked(BlockReason::PermissionDenied));
    }
    if visual && status["ocr_ready"] == false {
        return Err(ProbeError::Blocked(BlockReason::WarmingUp));
    }
    let list = sense("windows", json!({})).await?;
    let rows = list["windows"]
        .as_array()
        .ok_or_else(|| ProbeError::Transient("invalid window list".into()))?;
    let id = resolve(rows, t, &mut b.lock().unwrap())?;
    let mut params = json!({"window_id":id});
    if let Some(anchor) = &t.anchor {
        let r = sense(
            "locate",
            json!({"window_id":id,"text":anchor,"source":if visual{"ocr"}else{"ax"}}),
        )
        .await?;
        let matches = r["matches"].as_array();
        let mut binding = b.lock().unwrap();
        let Some(hit) = matches.filter(|v| v.len() == 1).and_then(|v| v.first()) else {
            binding.misses = binding.misses.saturating_add(1);
            return Err(if binding.misses >= 3 {
                ProbeError::TargetLost("anchor missing".into())
            } else {
                ProbeError::Transient("anchor missing".into())
            });
        };
        binding.misses = 0;
        let (x, y) = (
            hit["x"].as_f64().unwrap_or(0.),
            hit["y"].as_f64().unwrap_or(0.),
        );
        params["region"] = if let Some([dx, dy, w, h]) = t.region {
            json!({"x":x+dx,"y":y+dy,"width":w,"height":h})
        } else {
            hit.clone()
        };
    } else if let Some([x, y, w, h]) = t.region {
        params["region"] = json!({"x":x,"y":y,"width":w,"height":h});
    }
    if !visual {
        let r = sense("ax_read", params).await?;
        return Ok(Observation::new(
            json!({"exists":true,"role":r["role"]}),
            r["text"].as_str().map(str::to_owned),
        ));
    }
    params["include_image"] = json!(false);
    let r = sense("capture", params).await?;
    let text = r["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let hash = r["dhash"]
        .as_str()
        .and_then(|s| u64::from_str_radix(s, 16).ok())
        .ok_or_else(|| ProbeError::Transient("invalid dHash".into()))?;
    let mut binding = b.lock().unwrap();
    let reference = match &binding.hash {
        Some((old, old_text)) if (old ^ hash).count_ones() <= 2 && old_text == &text => *old,
        _ => {
            binding.hash = Some((hash, text.clone()));
            hash
        }
    };
    Ok(Observation::new(
        json!({"exists":true,"dhash":format!("{reference:016x}")}),
        Some(text),
    ))
}
