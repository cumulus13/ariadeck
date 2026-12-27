//! Minimal typed wrapper over aria2's JSON-RPC 2.0 interface.
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone)]
pub struct Aria2 {
    http: reqwest::Client,
}

impl Aria2 {
    pub fn new() -> Result<Self> {
        Ok(Self { http: reqwest::Client::builder().timeout(Duration::from_secs(10)).build()? })
    }

    pub async fn call(&self, url: &str, secret: &str, method: &str, mut params: Vec<Value>) -> Result<Value> {
        if !secret.is_empty() {
            params.insert(0, Value::String(format!("token:{secret}")));
        }
        let body = json!({ "jsonrpc": "2.0", "id": "ariadeck", "method": format!("aria2.{method}"), "params": params });
        // aria2 reports RPC errors with HTTP 400 and a JSON body, so parse before checking status.
        let res: Value = self.http.post(url).json(&body).send().await
            .map_err(|e| anyhow!("cannot reach aria2: {}", e.without_url()))?
            .json().await.context("aria2 sent an invalid response")?;
        if let Some(err) = res.get("error") {
            bail!("aria2: {}", err["message"].as_str().unwrap_or("unknown error"));
        }
        Ok(res["result"].clone())
    }
}
