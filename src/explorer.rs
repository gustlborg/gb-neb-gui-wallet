//! The history of an address from a NEB explorer (`GET /api/v1/address/{address}?page=N`), and the explorer's tip as a
//! second opinion on the node. The node alone decides what can be spent; the explorer only adds the list of past
//! payments, which the node does not keep.

use serde_json::Value;

use crate::net::Http;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Mined,
    In,
    Out,
    SelfPay,
    Carryover,
    Other,
}

#[derive(Debug, Clone)]
pub struct HistoryTx {
    pub txid: String,
    pub height: u32,
    pub time: u64,
    /// Change of the address's balance in base units.
    pub delta: i64,
    pub kind: Kind,
}

#[derive(Debug, Clone, Default)]
pub struct AddressHistory {
    pub balance: u64,
    pub txs: Vec<HistoryTx>,
    pub pages: u32,
}

fn valid_address(a: &str) -> bool {
    a.len() <= 100 && a.starts_with("neb1") && a.chars().all(|c| c.is_ascii_alphanumeric())
}

pub fn address_page(http: &Http, base: &str, address: &str, page: u32) -> Result<AddressHistory, String> {
    if !valid_address(address) {
        return Err("bad address".into());
    }
    let v = http.get_json(&format!("{base}/api/v1/address/{address}?page={}", page.clamp(1, 1000)))?;
    let num = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let mut out = AddressHistory {
        balance: num("balance_units"),
        pages: num("pages").min(1000) as u32,
        txs: Vec::new(),
    };
    for t in v.get("txs").and_then(Value::as_array).into_iter().flatten().take(100) {
        let txid = t.get("txid").and_then(Value::as_str).unwrap_or("");
        if txid.len() != 64 || !txid.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        out.txs.push(HistoryTx {
            txid: txid.to_ascii_lowercase(),
            height: t.get("height").and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32,
            time: t.get("time").and_then(Value::as_u64).unwrap_or(0),
            delta: t.get("delta_units").and_then(Value::as_i64).unwrap_or(0),
            kind: match t.get("kind").and_then(Value::as_str).unwrap_or("") {
                "mined" => Kind::Mined,
                "in" => Kind::In,
                "out" => Kind::Out,
                "self" => Kind::SelfPay,
                "carryover" => Kind::Carryover,
                _ => Kind::Other,
            },
        });
    }
    Ok(out)
}

/// The height of the explorer's index.
pub fn tip(http: &Http, base: &str) -> Result<u32, String> {
    let v = http.get_json(&format!("{base}/api/v1/stats"))?;
    v.get("index")
        .and_then(|i| i.get("height"))
        .and_then(Value::as_u64)
        .and_then(|h| u32::try_from(h).ok())
        .ok_or_else(|| "explorer: no height".into())
}

/// Link to a transaction on the explorer's website.
pub fn tx_url(base: &str, txid: &str) -> String {
    format!("{base}/tx/{txid}")
}

/// Link to a block on the explorer's website.
pub fn block_url(base: &str, height: u32) -> String {
    format!("{base}/block/{height}")
}

pub fn address_url(base: &str, address: &str) -> String {
    format!("{base}/address/{address}")
}
