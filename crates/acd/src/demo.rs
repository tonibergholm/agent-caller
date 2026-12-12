//! A single-use external producer. A choice only changes the printed receipt.
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use crate::hook_shim::producer_request;

pub fn run(dir: &Path) -> Result<()> {
    // Independent leases let two demos run without replacing each other's cards.
    let id = getrandom::u64().context("could not create a demo id")?;
    let base = format!("/external/v1/producers/demo-{id:016x}");
    let result = ask(dir, &base);
    let removed = producer_request(dir, "DELETE", base, Vec::new());
    result?;
    ensure!(removed.is_some(), "demo cleanup unconfirmed. The lease expires automatically.");
    Ok(())
}

fn ask(dir: &Path, base: &str) -> Result<()> {
    let put = |body: Value| -> Result<Value> {
        let reply = producer_request(dir, "PUT", format!("{base}/state"), serde_json::to_vec(&body)?)
            .context("could not reach the local producer API. Run `acd status` and check external=true")?;
        serde_json::from_str(&reply).context("invalid demo response")
    };
    let state = put(json!({
        "lease_ms": 90000,
        "items": [{
            "key": "colour", "agent_key": "sample",
            "agent": {"title": "Agent Caller demo"},
            "title": "Pick a sample colour",
            "detail": "Demo only. Your choice prints a receipt in the terminal.",
            "options": [{"id":"blue","label":"Blue"}, {"id":"green","label":"Green"}]
        }]
    }))?;
    ensure!(state["refused"] == json!([]), "daemon refused the demo");
    println!("Open Agent Caller and choose Blue or Green within 60 seconds.");
    for _ in 0..3 {
        let response = producer_request(dir, "GET", format!("{base}/answers?wait_ms=20000"), Vec::new())
            .context("lost the demo connection. Check `acd status`")?;
        let batch: Value = serde_json::from_str(&response)?;
        let answers = batch["answers"].as_array().context("invalid demo response")?;
        let Some(answer) = answers.first() else { continue };
        ensure!(answers.len() == 1 && answer["key"] == "colour", "unexpected demo item");
        return receive(answer, put);
    }
    bail!("demo timed out without an answer")
}

fn receive(answer: &Value, put: impl FnOnce(Value) -> Result<Value>) -> Result<()> {
    let id = answer["answer_id"].as_str().context("missing demo answer id")?;
    let expires = answer["expires_at_ms"].as_i64().context("missing demo deadline")?;
    let expired = expires <= chrono::Utc::now().timestamp_millis();
    let outcome = if expired {
        "failed"
    } else {
        let choice = match answer["option_id"].as_str() {
            Some("blue") => "Blue",
            Some("green") => "Green",
            _ => bail!("unexpected demo option"),
        };
        println!("Demo received {choice}.");
        "applied"
    };
    let ack = put(json!({"lease_ms": 30000, "acks":[{"answer_id":id,"outcome":outcome}]}))?;
    ensure!(ack["ack_refused"] == json!([]), "daemon did not accept the demo receipt");
    ensure!(!expired, "demo answer expired");
    println!("Receipt accepted by acd. No command was run.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_answer_is_acknowledged_as_failed() {
        let answer = json!({"answer_id":"late", "option_id":"green", "expires_at_ms":0});
        let mut sent = None;
        let result = receive(&answer, |body| {
            sent = Some(body);
            Ok(json!({"ack_refused":[]}))
        });
        assert_eq!(sent.unwrap()["acks"], json!([{"answer_id":"late","outcome":"failed"}]));
        assert_eq!(result.unwrap_err().to_string(), "demo answer expired");
    }
}
