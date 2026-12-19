use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use furin_core::{BrowserDriver, BrowserRead, Observation, Sample, TabTarget};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Mutex};
use tokio::net::TcpStream;
use tokio_tungstenite::{tungstenite::Message, MaybeTlsStream, WebSocketStream};
const READER: &str = include_str!("../../../extension/chrome/reader.js");

pub fn expression(s: &str) -> Result<BrowserRead> {
    if matches!(
        s,
        "document.title" | "document.readyState" | "document.visibilityState" | "location.pathname"
    ) {
        return Ok(BrowserRead::Eval(s.into()));
    }
    if let Some(raw) = s.strip_prefix("fetch(").and_then(|s| s.strip_suffix(')')) {
        return Ok(BrowserRead::Fetch(
            serde_json::from_str(raw).context("expected JSON string path")?,
        ));
    }
    bail!("unsupported read expression")
}
pub fn validate(t: &TabTarget, r: &BrowserRead) -> Result<()> {
    if let Some(endpoint) = &t.cdp {
        if endpoint != "auto" {
            local_url(endpoint)?;
        }
    }
    if let Some(p) = &t.url_match {
        regex::Regex::new(p).map_err(|_| anyhow::anyhow!("invalid URL pattern"))?;
    }
    ensure!(
        matches!(r, BrowserRead::ListTabs) || t.target_id.is_some() || t.url_match.is_some(),
        "select a target ID or URL pattern"
    );
    match r {
        BrowserRead::Eval(s) => ensure!(
            matches!(expression(s)?, BrowserRead::Eval(_)),
            "unsupported expression"
        ),
        BrowserRead::CaptureResponse(_) => {
            ensure!(t.cdp.is_some(), "response subscription requires CDP")
        }
        _ => {}
    }
    Ok(())
}
fn local_url(s: &str) -> Result<Url> {
    let u = Url::parse(s).context("invalid debugging endpoint")?;
    ensure!(
        matches!(u.scheme(), "http" | "ws")
            && u.username().is_empty()
            && u.password().is_none()
            && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
        "expected loopback HTTP or WebSocket endpoint"
    );
    Ok(u)
}
pub fn auto_endpoint() -> String {
    if let Some(p) = std::env::var_os("FURIN_CDP_PROFILE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join("Library/Application Support/Google/Chrome"))
        })
    {
        if let Some(port) = std::fs::read_to_string(p.join("DevToolsActivePort"))
            .ok()
            .and_then(|s| s.lines().next()?.parse::<u16>().ok())
        {
            return format!("http://127.0.0.1:{port}");
        }
    }
    "http://127.0.0.1:9222".into()
}
type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
struct Cdp {
    ws: Ws,
    id: u64,
    session: Option<String>,
}
impl Cdp {
    async fn connect(endpoint: &str) -> Result<Self> {
        let endpoint = if endpoint == "auto" {
            auto_endpoint()
        } else {
            endpoint.into()
        };
        let url = local_url(&endpoint)?;
        let addr = if url.scheme() == "http" {
            let http = Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let mut r = http
                .get(url.join("/json/version")?)
                .send()
                .await?
                .error_for_status()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = r.chunk().await? {
                ensure!(
                    bytes.len() + chunk.len() <= 65536,
                    "version document too large"
                );
                bytes.extend_from_slice(&chunk);
            }
            let v: Value = serde_json::from_slice(&bytes)?;
            local_url(
                v["webSocketDebuggerUrl"]
                    .as_str()
                    .context("missing debugger endpoint")?,
            )?
        } else {
            url
        };
        ensure!(addr.scheme() == "ws", "expected WebSocket endpoint");
        let (ws, _) = tokio_tungstenite::connect_async(addr.as_str()).await?;
        Ok(Self {
            ws,
            id: 0,
            session: None,
        })
    }
    async fn next(&mut self) -> Result<Value> {
        loop {
            match self.ws.next().await.context("debugger disconnected")?? {
                Message::Text(s) => return Ok(serde_json::from_str(s.as_str())?),
                Message::Close(_) => bail!("debugger disconnected"),
                _ => {}
            }
        }
    }
    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        let mut msg = json!({"id":self.id,"method":method,"params":params});
        if let Some(s) = &self.session {
            msg["sessionId"] = json!(s);
        }
        self.ws.send(Message::Text(msg.to_string().into())).await?;
        loop {
            let v = self.next().await?;
            if v["id"] == self.id {
                ensure!(v.get("error").is_none(), "debugger command failed");
                return Ok(v["result"].clone());
            }
        }
    }
    async fn with_json_body(&mut self, request: &str, mut metadata: Value) -> Value {
        if let Ok(body) = self
            .call("Network.getResponseBody", json!({"requestId":request}))
            .await
        {
            if let Some(raw) = body["body"].as_str() {
                let value = if body["base64Encoded"] == true && raw.len() <= 349528 {
                    base64::engine::general_purpose::STANDARD
                        .decode(raw)
                        .ok()
                        .filter(|v| v.len() <= 262144)
                        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
                } else if raw.len() <= 262144 {
                    serde_json::from_str(raw).ok()
                } else {
                    None
                };
                if let Some(value) = value {
                    metadata["json"] = value;
                }
            }
        }
        metadata
    }

    async fn capture_response(&mut self, url: &Url, path: &str) -> Result<Value> {
        let expected = url.join(path)?;
        ensure!(
            expected.origin() == url.origin(),
            "expected same-origin response"
        );
        self.call("Page.enable", json!({})).await?;
        // Limit the DevTools payload cache, including decompressed response bodies.
        self.call(
            "Network.enable",
            json!({"maxTotalBufferSize": 1048576, "maxResourceBufferSize": 262144}),
        )
        .await?;
        let mut pending_json: Option<(String, Value)> = None;
        loop {
            let msg = self.next().await?;
            if msg["sessionId"] != json!(self.session) {
                continue;
            }
            let params = &msg["params"];
            if msg["method"] == "Page.frameNavigated" && params["frame"]["parentId"].is_null() {
                if let Some(dest) = params["frame"]["url"]
                    .as_str()
                    .and_then(|s| Url::parse(s).ok())
                {
                    if login(&dest) || dest.origin() != url.origin() {
                        bail!("auth_expired");
                    }
                }
            }
            if let Some((request, metadata)) = &pending_json {
                if params["requestId"] == *request {
                    match msg["method"].as_str() {
                        Some("Network.loadingFinished") => {
                            return Ok(self.with_json_body(request, metadata.clone()).await);
                        }
                        Some("Network.loadingFailed") => bail!("response unavailable"),
                        _ => {}
                    }
                }
                continue;
            }
            let res = match msg["method"].as_str() {
                Some("Network.responseReceived") => &params["response"],
                Some("Network.requestWillBeSent") => &params["redirectResponse"],
                _ => continue,
            };
            if res["url"] == expected.as_str() {
                let status = res["status"].as_f64().unwrap_or(0.) as u16;
                if matches!(status, 401 | 302) {
                    bail!("auth_expired");
                }
                let metadata = json!({"exists":true,"status":status,"mime_type":res["mimeType"]});
                let mime = res["mimeType"].as_str().unwrap_or("");
                if msg["method"] == "Network.responseReceived"
                    && (mime == "application/json" || mime.ends_with("+json"))
                {
                    if let Some(id) = params["requestId"].as_str() {
                        pending_json = Some((id.to_owned(), metadata));
                        continue;
                    }
                }
                return Ok(metadata);
            }
        }
    }
    async fn tabs(&mut self) -> Result<Vec<Value>> {
        let r = self.call("Target.getTargets", json!({})).await?;
        Ok(r["targetInfos"]
            .as_array()
            .context("missing targets")?
            .iter()
            .filter(|v| v["type"] == "page")
            .filter_map(|v| {
                let mut u = Url::parse(v["url"].as_str()?).ok()?;
                if !matches!(u.scheme(), "http" | "https") {
                    return None;
                }
                u.set_fragment(None);
                u.set_query(None);
                Some(json!({"id":v["targetId"],"url":u.as_str(),"title":v["title"]}))
            })
            .collect())
    }
}
pub async fn reachable() -> bool {
    matches!(
        tokio::time::timeout(std::time::Duration::from_millis(450), Cdp::connect("auto")).await,
        Ok(Ok(_))
    )
}
pub struct Browser {
    pub bound: Mutex<Option<(String, String)>>,
}
impl BrowserDriver for Browser {
    fn read<'a>(&'a self, t: &'a TabTarget, r: &'a BrowserRead) -> Sample<'a> {
        Box::pin(async move { self.observe(t, r).await.map_err(super::native::classify) })
    }
}
impl Browser {
    fn bind(&self, t: &TabTarget, tabs: &[Value]) -> Result<(String, Url)> {
        let mut bound = self.bound.lock().unwrap();
        let id = bound.as_ref().map(|(id, _)| id).or(t.target_id.as_ref());
        let pat = t
            .url_match
            .as_ref()
            .map(|s| regex::Regex::new(s))
            .transpose()?;
        let mut selected = tabs.iter().filter(|v| {
            id.is_none_or(|id| v["id"] == *id)
                && (bound.is_some()
                    || pat
                        .as_ref()
                        .is_none_or(|p| p.is_match(v["url"].as_str().unwrap_or(""))))
        });
        let tab = selected.next().context("target_lost")?;
        ensure!(selected.next().is_none(), "target_lost");
        let u = Url::parse(tab["url"].as_str().context("target_lost")?)?;
        if login(&u)
            || bound
                .as_ref()
                .is_some_and(|(_, origin)| origin != &u.origin().ascii_serialization())
        {
            bail!("auth_expired");
        }
        let id = tab["id"].as_str().context("target_lost")?.to_string();
        *bound = Some((id.clone(), u.origin().ascii_serialization()));
        Ok((id, u))
    }
    async fn observe(&self, t: &TabTarget, r: &BrowserRead) -> Result<Observation> {
        let mut result = if let Some(endpoint) = &t.cdp {
            let mut c = Cdp::connect(endpoint).await?;
            let tabs = c.tabs().await?;
            if matches!(r, BrowserRead::ListTabs) {
                json!({"tabs":tabs})
            } else {
                let (id, url) = self.bind(t, &tabs)?;
                let attach = c
                    .call(
                        "Target.attachToTarget",
                        json!({"targetId":id,"flatten":true}),
                    )
                    .await?;
                c.session = Some(
                    attach["sessionId"]
                        .as_str()
                        .context("attach failed")?
                        .into(),
                );
                if let BrowserRead::CaptureResponse(path) = r {
                    c.capture_response(&url, path).await?
                } else {
                    let frame = c.call("Page.getFrameTree", json!({})).await?;
                    let id = &frame["frameTree"]["frame"]["id"];
                    let world = c
                        .call(
                            "Page.createIsolatedWorld",
                            json!({"frameId":id,"worldName":"Furin observation"}),
                        )
                        .await?;
                    let exp = format!(
                        "({READER})({},{})",
                        serde_json::to_string(r)?,
                        serde_json::to_string(&url.origin().ascii_serialization())?
                    );
                    let v=c.call("Runtime.evaluate",json!({"expression":exp,"contextId":world["executionContextId"],"awaitPromise":true,"returnByValue":true})).await?;
                    ensure!(
                        v.get("exceptionDetails").is_none(),
                        "page observation failed"
                    );
                    v["result"]["value"].clone()
                }
            }
        } else {
            let path = furin_sense_client::root()?.join("browser.sock");
            let v =
                furin_sense_client::call(&path, "observe", json!({"read":BrowserRead::ListTabs}))
                    .await?;
            if matches!(r, BrowserRead::ListTabs) {
                v
            } else {
                let (id, url) = self.bind(t, v["tabs"].as_array().context("missing tabs")?)?;
                furin_sense_client::call(
                    &path,
                    "observe",
                    json!({"read":r,"target_id":id,"origin":url.origin().ascii_serialization()}),
                )
                .await?
            }
        };
        if let Some(error) = result["error"].as_str() {
            bail!(
                "{}",
                match error {
                    "auth_expired" => "auth_expired",
                    "target_lost" => "target_lost",
                    _ => "browser read failed",
                }
            );
        }
        if matches!(r, BrowserRead::ListTabs) {
            result["exists"] = json!(true);
        }
        let text = result["text"].as_str().map(str::to_owned);
        Ok(Observation::new(result, text))
    }
}
fn login(u: &Url) -> bool {
    u.path_segments().into_iter().flatten().any(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "login" | "signin" | "sign-in"
        )
    })
}
