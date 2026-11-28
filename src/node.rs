//! Reads the chain from a NEB node over JSON-RPC and hands it signed payments.
//!
//! Only calls that the project's public node serves are used: `getblockcount`, `getblockhash`, `getutxos` and
//! `sendrawtransaction`. Every
//! answer is checked for its form before it is used, and the node must be on the chosen network (its block 0 is the
//! genesis block of that network) before anything else is asked.

use std::collections::BTreeMap;

use neb_chain::OutPoint;
use neb_chain::tx::{LOCK_MULTISIG, LOCK_SINGLE};
use neb_wallet::OwnedUtxo;
use serde_json::{Value, json};

use crate::keyfile::{KeyInfo, hex};
use crate::net::Http;

/// Block 0 of the main network (`neb-node` 1.0.x).
pub const MAINNET_GENESIS: &str = "da2f5af7bb4c5e2bcc8d558b2f4f01d4c88557a943e6cff9cd035638fe9439ae";
/// Block 0 of the test network.
pub const TESTNET_GENESIS: &str = "8271952aba2ac5340c1dfe884caa1f2c6ee765487fa2117ddcd90710ce87248d";

/// Outputs asked for in one `getutxos` call.
const PAGE: usize = 1000;
/// Reads of the whole set before giving up when the tip keeps moving.
const ATTEMPTS: usize = 4;
/// A wallet with more outputs than this is not read in full (the scan would take minutes).
const MAX_OUTPUTS: usize = 100_000;

pub fn hex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// A node at `base` (`https://host` or `http://127.0.0.1:8432`).
#[derive(Clone)]
pub struct Node {
    pub http: Http,
    pub base: String,
}

/// The unspent outputs of the wallet's keys at `tip`.
#[derive(Debug, Clone)]
pub struct Coins {
    pub utxos: Vec<OwnedUtxo>,
    pub tip: u32,
}

impl Coins {
    /// True when a transaction in the next block may spend `u` (coinbase outputs wait 100 blocks).
    pub fn spendable(&self, u: &OwnedUtxo) -> bool {
        u.mature(self.tip.saturating_add(1))
    }
    pub fn total(&self) -> u64 {
        self.utxos.iter().fold(0u64, |s, u| s.saturating_add(u.amount))
    }
    pub fn mature_total(&self) -> u64 {
        self.utxos.iter().filter(|u| self.spendable(u)).fold(0u64, |s, u| s.saturating_add(u.amount))
    }
    pub fn immature_total(&self) -> u64 {
        self.total().saturating_sub(self.mature_total())
    }
}

fn int<T: TryFrom<i64>>(entry: &Value, name: &str) -> Result<T, String> {
    let n = entry.get(name).and_then(Value::as_i64).ok_or_else(|| format!("node: an output has no integer {name}"))?;
    T::try_from(n).map_err(|_| format!("node: {name} is out of range"))
}

/// One entry of a `getutxos` answer for the lock `lock_data`.
fn parse_utxo(entry: &Value, lock_data: [u8; 32]) -> Result<OwnedUtxo, String> {
    let txid = entry.get("txid").and_then(Value::as_str).and_then(hex32).ok_or("node: a txid is not 64 hex characters")?;
    let coinbase = entry.get("coinbase").and_then(Value::as_bool).ok_or("node: coinbase is not a boolean")?;
    let amount: u64 = int(entry, "amount")?;
    if amount == 0 || amount > neb_chain::COIN * 1_000_000_000 {
        return Err("node: an output amount is out of range".into());
    }
    Ok(OwnedUtxo {
        outpoint: OutPoint { txid, index: int(entry, "index")? },
        amount,
        lock_type: int(entry, "locktype")?,
        lock_data,
        height: int(entry, "height")?,
        coinbase,
    })
}

impl Node {
    pub fn new(http: Http, base: impl Into<String>) -> Node {
        Node { http, base: base.into() }
    }

    fn call(&self, method: &str, params: Vec<Value>) -> Result<Value, String> {
        self.http.rpc(&self.base, method, params)
    }

    pub fn tip(&self) -> Result<u32, String> {
        let n = self.call("getblockcount", vec![])?.as_u64().ok_or("node: the block count is not an integer")?;
        u32::try_from(n).map_err(|_| "node: the block count is out of range".to_string())
    }

    pub fn block_hash(&self, height: u32) -> Result<[u8; 32], String> {
        let v = self.call("getblockhash", vec![json!(height)])?;
        v.as_str().and_then(hex32).ok_or_else(|| "node: a block hash is not 64 hex characters".to_string())
    }

    /// The block at `height`, decoded (the node gives it as hex).
    pub fn block(&self, height: u32) -> Result<neb_chain::Block, String> {
        let hash = self.block_hash(height)?;
        let v = self.call("getblock", vec![json!(hex(&hash))])?;
        let text = v.as_str().ok_or("node: getblock did not give a hex string")?;
        if text.len() % 2 != 0 || !text.is_ascii() {
            return Err("node: a block is not hex".into());
        }
        let bytes: Option<Vec<u8>> = (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()).collect();
        neb_chain::Block::decode(&bytes.ok_or("node: a block is not hex")?).map_err(|e| format!("node: block {height}: {e}"))
    }

    /// The chain id (block 0). It must be `expected`, or the node is on another network.
    pub fn check_network(&self, expected: &str) -> Result<[u8; 32], String> {
        let id = self.block_hash(0)?;
        if hex(&id) != expected {
            return Err(format!("this node is on another network (block 0 is {}…)", &hex(&id)[..16]));
        }
        Ok(id)
    }

    /// Every unspent output with this lock data and lock type, read by pages in outpoint order.
    fn outputs_of(
        &self,
        lock_type: u8,
        lock_data: [u8; 32],
        into: &mut BTreeMap<OutPoint, OwnedUtxo>,
        read: &mut usize,
    ) -> Result<(), String> {
        let mut after: Option<OutPoint> = None;
        loop {
            let mut params = vec![json!(hex(&lock_data)), json!(PAGE)];
            if let Some(last) = after {
                params.push(json!(hex(&last.txid)));
                params.push(json!(last.index));
            }
            let answer = self.call("getutxos", params)?;
            let page = answer.as_array().ok_or("node: getutxos did not give a list")?;
            if page.len() > PAGE {
                return Err("node: getutxos gave more outputs than asked for".into());
            }
            for entry in page {
                let utxo = parse_utxo(entry, lock_data)?;
                // pages come in outpoint order: anything else could loop for ever
                if after.is_some_and(|last| utxo.outpoint <= last) {
                    return Err("node: getutxos pages are not in order".into());
                }
                after = Some(utxo.outpoint);
                // every entry counts, also those of another lock type, so that no answer can keep the scan going
                *read += 1;
                if *read > MAX_OUTPUTS {
                    return Err(format!("the wallet has more than {MAX_OUTPUTS} outputs"));
                }
                // the call selects by lock data alone: an output of another lock type is not the wallet's
                if utxo.lock_type == lock_type {
                    into.insert(utxo.outpoint, utxo);
                }
            }
            if page.len() < PAGE {
                return Ok(());
            }
        }
    }

    /// The unspent outputs of `keys`. The pages are separate calls, so the set is read again when the tip moved.
    pub fn coins(&self, keys: &[KeyInfo]) -> Result<Coins, String> {
        let mut tip = self.tip()?;
        for _ in 0..ATTEMPTS {
            let mut utxos = BTreeMap::new();
            let mut read = 0usize;
            for key in keys {
                self.outputs_of(LOCK_SINGLE, key.lock, &mut utxos, &mut read)?;
                self.outputs_of(LOCK_MULTISIG, key.multisig_lock, &mut utxos, &mut read)?;
            }
            let after = self.tip()?;
            if after == tip {
                if utxos.values().any(|u: &OwnedUtxo| u.height > tip) {
                    return Err("node: an output is newer than the tip".into());
                }
                return Ok(Coins { utxos: utxos.into_values().collect(), tip });
            }
            tip = after;
        }
        Err("the chain moved during every read of the coins: try again".into())
    }

    /// True when an unspent output of `txid` holds `lock` (an output of a payment to that lock is on the chain).
    pub fn has_output_of(&self, lock: [u8; 32], txid: &[u8; 32]) -> Result<bool, String> {
        let mut after: Option<OutPoint> = None;
        for _ in 0..20 {
            let mut params = vec![json!(hex(&lock)), json!(PAGE)];
            if let Some(last) = after {
                params.push(json!(hex(&last.txid)));
                params.push(json!(last.index));
            }
            let answer = self.call("getutxos", params)?;
            let page = answer.as_array().ok_or("node: getutxos did not give a list")?;
            for entry in page {
                let u = parse_utxo(entry, lock)?;
                if &u.outpoint.txid == txid {
                    return Ok(true);
                }
                if after.is_some_and(|last| u.outpoint <= last) {
                    return Err("node: getutxos pages are not in order".into());
                }
                after = Some(u.outpoint);
            }
            if page.len() < PAGE {
                break;
            }
        }
        Ok(false)
    }

    /// Hands a signed transaction to the node and returns the txid it reports.
    pub fn send(&self, tx_hex: &str) -> Result<[u8; 32], String> {
        let v = self.call("sendrawtransaction", vec![json!(tx_hex)])?;
        v.as_str().and_then(hex32).ok_or_else(|| "node: the txid is not 64 hex characters".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The project's public node over HTTPS answers and is on the main network. Needs the internet.
    #[test]
    #[ignore]
    fn public_node_answers() {
        let http = Http::new(None, false).unwrap();
        let node = Node::new(http, crate::config::PUBLIC_NODE);
        node.check_network(MAINNET_GENESIS).unwrap();
        assert!(node.tip().unwrap() > 12_000);
        assert!(node.check_network(TESTNET_GENESIS).is_err());
    }

    #[test]
    fn utxo_entries_are_checked() {
        let txid = "ab".repeat(32);
        let good = json!({"txid": txid, "index": 3, "amount": 1_900_000_000u64, "locktype": 1, "height": 42, "coinbase": true});
        let u = parse_utxo(&good, [7; 32]).unwrap();
        assert_eq!((u.outpoint.index, u.amount, u.lock_type, u.height, u.coinbase), (3, 1_900_000_000, 1, 42, true));
        for bad in [
            json!({"index": 0, "amount": 1, "locktype": 1, "height": 1, "coinbase": false}),
            json!({"txid": txid, "index": -1, "amount": 1, "locktype": 1, "height": 1, "coinbase": false}),
            json!({"txid": txid, "index": 0, "amount": 0, "locktype": 1, "height": 1, "coinbase": false}),
            json!({"txid": txid, "index": 0, "amount": 1, "locktype": 300, "height": 1, "coinbase": false}),
            json!({"txid": txid, "index": 0, "amount": 1, "locktype": 1, "height": 1, "coinbase": 1}),
            json!({"txid": "zz", "index": 0, "amount": 1, "locktype": 1, "height": 1, "coinbase": false}),
        ] {
            assert!(parse_utxo(&bad, [0; 32]).is_err(), "{bad}");
        }
    }
}
