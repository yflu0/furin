use crate::{duration, Observation};
use anyhow::{bail, ensure, Result};
use pest::{iterators::Pair, Parser};
use pest_derive::Parser;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json_path::JsonPath;

#[derive(Parser)]
#[grammar = "condition.pest"]
struct Grammar;

pub enum Condition {
    Or(Vec<Self>),
    And(Vec<Self>),
    Not(Box<Self>),
    Changed,
    Stable(i64),
    Numeric(String, String, Value),
    Json(JsonPath, String, Value, Option<Regex>),
    Contains(String),
    Regex(Regex),
    Presence(bool, String),
}
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub failures: u32,
    pub last: String,
    pub since: i64,
    pub consecutive: u32,
    pub last_hit: Option<i64>,
    pub baseline: String,
}
impl History {
    pub fn observe(&mut self, c: &Condition, o: &Observation, n: u32, cooldown: i64) -> bool {
        if self.last != o.fingerprint {
            self.since = o.at;
        }
        if self.consecutive == 0 {
            self.baseline = self.last.clone();
        }
        let yes = c.eval(o, self);
        self.last = o.fingerprint.clone();
        self.consecutive = if yes {
            self.consecutive.saturating_add(1)
        } else {
            0
        };
        if self.consecutive >= n
            && self
                .last_hit
                .is_none_or(|last| o.at.saturating_sub(last) >= cooldown)
        {
            self.last_hit = Some(o.at);
            self.consecutive = 0;
            true
        } else {
            false
        }
    }
}
fn re(s: &str) -> Result<Regex> {
    Ok(Regex::new(&s[1..s.len() - 1].replace("\\/", "/"))?)
}
fn cmp(a: &Value, op: &str, b: &Value) -> bool {
    match op {
        "==" => a == b,
        "!=" => a != b,
        "in" => b.as_array().is_some_and(|v| v.contains(a)),
        _ => {
            let ord = match (a, b) {
                (Value::Number(x), Value::Number(y)) => {
                    match (x.as_i64(), y.as_i64(), x.as_u64(), y.as_u64()) {
                        (Some(l), Some(r), _, _) => Some(l.cmp(&r)),
                        (_, _, Some(l), Some(r)) => Some(l.cmp(&r)),
                        _ => x.as_f64().partial_cmp(&y.as_f64()),
                    }
                }
                (Value::String(l), Value::String(r)) => Some(l.cmp(r)),
                _ => None,
            };
            ord.is_some_and(|c| match op {
                ">" => c.is_gt(),
                "<" => c.is_lt(),
                ">=" => c.is_ge(),
                "<=" => c.is_le(),
                _ => false,
            })
        }
    }
}
impl Condition {
    pub fn parse(input: &str) -> Result<Self> {
        ensure!(input.len() <= 8192, "condition too long");
        let root = Grammar::parse(Rule::root, input)
            .map_err(|_| anyhow::anyhow!("invalid condition syntax"))?
            .next()
            .unwrap();
        Self::build(root, 0)
    }
    fn build(p: Pair<Rule>, depth: usize) -> Result<Self> {
        ensure!(depth < 96, "condition nesting too deep");
        let rule = p.as_rule();
        let mut it = p.into_inner();
        Ok(match rule {
            Rule::root | Rule::unary | Rule::group | Rule::text_cmp => {
                Self::build(it.next().unwrap(), depth + 1)?
            }
            Rule::and => Self::And(
                it.map(|child| Self::build(child, depth + 1))
                    .collect::<Result<_>>()?,
            ),
            Rule::or => Self::Or(
                it.map(|child| Self::build(child, depth + 1))
                    .collect::<Result<_>>()?,
            ),
            Rule::neg => Self::Not(Box::new(Self::build(it.next().unwrap(), depth + 1)?)),
            Rule::changed => Self::Changed,
            Rule::stable => Self::Stable(duration(it.next().unwrap().as_str().trim())?),
            Rule::numeric => {
                let key = it.next().unwrap().as_str();
                let op = it.next().unwrap().as_str();
                ensure!(op != "~" && op != "in", "invalid numeric operator");
                Self::Numeric(
                    key.into(),
                    op.into(),
                    serde_json::from_str(it.next().unwrap().as_str())?,
                )
            }
            Rule::contains => Self::Contains(serde_json::from_str(it.next().unwrap().as_str())?),
            Rule::regex => Self::Regex(re(it.next().unwrap().as_str())?),
            Rule::presence => {
                let exists = it.next().unwrap().as_str() == "exists";
                let s = it.next().map(|s| s.as_str().trim()).unwrap_or("");
                Self::Presence(
                    exists,
                    if s.starts_with('"') {
                        serde_json::from_str(s)?
                    } else {
                        s.into()
                    },
                )
            }
            Rule::json_cmp => {
                let path = JsonPath::parse(it.next().unwrap().as_str().trim())?;
                let op = it.next().unwrap().as_str();
                let raw = it.next().unwrap().as_str();
                let (value, regex) = if op == "~" {
                    (
                        Value::Null,
                        Some(if raw.starts_with('/') {
                            re(raw)?
                        } else {
                            Regex::new(&serde_json::from_str::<String>(raw)?)?
                        }),
                    )
                } else {
                    (serde_json::from_str(raw)?, None)
                };
                Self::Json(path, op.into(), value, regex)
            }
            _ => bail!("invalid condition"),
        })
    }
    pub fn eval(&self, o: &Observation, h: &History) -> bool {
        match self {
            Self::Or(v) => v.iter().any(|c| c.eval(o, h)),
            Self::And(v) => v.iter().all(|c| c.eval(o, h)),
            Self::Not(c) => !c.eval(o, h),
            Self::Changed => !h.baseline.is_empty() && h.baseline != o.fingerprint,
            Self::Stable(ms) => o.at.saturating_sub(h.since) >= *ms,
            Self::Numeric(k, op, b) => o.value.get(k).is_some_and(|a| cmp(a, op, b)),
            Self::Json(path, op, b, r) => path
                .query(o.value.get("json").unwrap_or(&o.value))
                .all()
                .into_iter()
                .any(|a| {
                    if let Some(re) = r {
                        a.as_str().is_some_and(|s| re.is_match(s))
                    } else {
                        cmp(a, op, b)
                    }
                }),
            Self::Regex(r) => o.text.as_ref().is_some_and(|s| r.is_match(s)),
            Self::Contains(s) => o.text.as_ref().is_some_and(|t| t.contains(s)),
            Self::Presence(exists, selector) => {
                let found = if selector.is_empty() {
                    o.value.get("exists").and_then(Value::as_bool)
                } else if selector.starts_with('$') {
                    JsonPath::parse(selector).ok().map(|p| {
                        !p.query(o.value.get("json").unwrap_or(&o.value))
                            .all()
                            .is_empty()
                    })
                } else {
                    o.value
                        .get("selectors")
                        .and_then(|v| v.get(selector))
                        .and_then(Value::as_bool)
                        .or_else(|| {
                            (o.value.get("target").and_then(Value::as_str) == Some(selector))
                                .then(|| o.value["exists"].as_bool())
                                .flatten()
                        })
                };
                found == Some(*exists)
            }
        }
    }
}
