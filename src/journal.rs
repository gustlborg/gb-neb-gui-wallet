//! The payments this wallet sent, kept per wallet and network. Not secret (signed transactions are public once sent).
//!
//! A payment is written here before it is handed to the node, so that nothing can get lost between the two. While it
//! waits for a block it is `Pending` and its coins stay reserved: the next payment does not choose them again (the node
//! would refuse a second spend, and the scan of the chain does not see the mempool). It is sent again every few minutes,
//! since a node that restarts forgets its mempool.
//!
//! A payment becomes `Confirmed` only on evidence from the node: its change output is on the chain, or an output of it to
//! a recipient is. When its coins are spent on the chain without such evidence (a conflicting payment, or a recipient
//! who spent the output at once), it becomes `Unclear` after three reads in a row, or `Confirmed` if the explorer also
//! lists it. A read whose height went backwards changes nothing.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use neb_chain::OutPoint;
use serde::{Deserialize, Serialize};

use crate::config::{Network, create_private_dir};
use crate::keyfile::{hex, write_private_atomic};
use crate::node::{Coins, hex32};

/// Seconds between two sends of the same pending payment.
pub const RESEND_EVERY: u64 = 300;
/// Reads in a row with the coins gone and no evidence before a payment is `Unclear`.
const GONE_READS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Pending,
    Confirmed,
    /// Its coins are spent on the chain, but nothing shows that this payment did it.
    Unclear,
    /// The user released its coins; the payment may still be in a block later.
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub txid: String,
    pub hex: String,
    pub time: u64,
    pub inputs: Vec<(String, u32)>,
    pub recipients: Vec<(String, u64)>,
    pub fee: u64,
    pub change: u64,
    /// Index of the change output, when there is one.
    pub change_index: Option<u32>,
    pub state: State,
    pub last_send: u64,
    /// The tip when the payment was first seen confirmed.
    pub confirmed_tip: Option<u32>,
    #[serde(default)]
    pub gone_reads: u32,
}

impl Sent {
    pub fn outpoints(&self) -> impl Iterator<Item = OutPoint> + '_ {
        self.inputs.iter().filter_map(|(t, i)| hex32(t).map(|txid| OutPoint { txid, index: *i }))
    }
    pub fn total(&self) -> u64 {
        self.recipients.iter().fold(0u64, |s, r| s.saturating_add(r.1))
    }
    pub fn debit(&self) -> u64 {
        self.total().saturating_add(self.fee)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Journal {
    pub sent: Vec<Sent>,
    #[serde(default)]
    pub last_tip: u32,
    #[serde(skip)]
    path: PathBuf,
}

/// The journal of an open wallet, shared by the window and the tasks that sign and send.
pub type Shared = Arc<Mutex<Journal>>;

pub fn lock(j: &Shared) -> MutexGuard<'_, Journal> {
    j.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Journal {
    /// The journal of the wallet whose first key has `first_lock`, on `network`. A damaged file is kept aside as
    /// `.broken` and a new journal starts.
    pub fn open(dir: PathBuf, first_lock: &[u8; 32], network: Network) -> Journal {
        let path = dir.join(format!("{}-{}.json", &hex(first_lock)[..24], network.tag()));
        let mut j = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Journal>(&bytes) {
                Ok(j) => j,
                Err(_) => {
                    let _ = std::fs::rename(&path, path.with_extension("json.broken"));
                    Journal::default()
                }
            },
            Err(_) => Journal::default(),
        };
        j.path = path;
        j
    }

    pub fn save(&self) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            create_private_dir(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_private_atomic(&self.path, &text).map_err(|e| format!("payment journal: {e}"))
    }

    pub fn add(&mut self, sent: Sent) {
        self.sent.retain(|s| s.txid != sent.txid);
        self.sent.insert(0, sent);
        self.sent.truncate(2000);
    }

    pub fn remove(&mut self, txid: &str) {
        self.sent.retain(|s| s.txid != txid);
    }

    /// Coins that a pending payment spends.
    pub fn reserved(&self) -> BTreeSet<OutPoint> {
        self.sent.iter().filter(|s| s.state == State::Pending).flat_map(|s| s.outpoints()).collect()
    }

    /// The txids of every payment in the journal.
    pub fn txids(&self) -> impl Iterator<Item = &str> {
        self.sent.iter().map(|s| s.txid.as_str())
    }

    pub fn pending(&self) -> impl Iterator<Item = &Sent> {
        self.sent.iter().filter(|s| s.state == State::Pending)
    }

    /// Payments whose state can still change: pending, unclear and released ones of the last week.
    pub fn open_txids(&self, now: u64) -> Vec<Sent> {
        self.sent
            .iter()
            .filter(|s| s.state != State::Confirmed && now.saturating_sub(s.time) < 7 * 86_400)
            .take(20)
            .cloned()
            .collect()
    }

    /// Updates the states. `node_seen` holds txids with an output to a recipient on the chain (from the node);
    /// `explorer_txids` the txids the explorer lists. Returns true on a change.
    pub fn update(&mut self, coins: &Coins, node_seen: &BTreeSet<String>, explorer_txids: &BTreeSet<String>) -> bool {
        if coins.tip < self.last_tip {
            return false;
        }
        let mut changed = coins.tip != self.last_tip;
        self.last_tip = coins.tip;
        let unspent: BTreeSet<OutPoint> = coins.utxos.iter().map(|u| u.outpoint).collect();
        for s in self.sent.iter_mut().filter(|s| s.state != State::Confirmed) {
            let change_on_chain = match (hex32(&s.txid), s.change_index) {
                (Some(t), Some(i)) => unspent.contains(&OutPoint { txid: t, index: i }),
                _ => false,
            };
            if change_on_chain || node_seen.contains(&s.txid) {
                s.state = State::Confirmed;
                s.confirmed_tip = Some(coins.tip);
                changed = true;
                continue;
            }
            if s.state != State::Pending {
                continue;
            }
            let inputs_gone = s.outpoints().all(|o| !unspent.contains(&o));
            if !inputs_gone {
                if s.gone_reads != 0 {
                    s.gone_reads = 0;
                    changed = true;
                }
                continue;
            }
            s.gone_reads = s.gone_reads.saturating_add(1);
            changed = true;
            if explorer_txids.contains(&s.txid) {
                s.state = State::Confirmed;
                s.confirmed_tip = Some(coins.tip);
            } else if s.gone_reads >= GONE_READS {
                s.state = State::Unclear;
            }
        }
        changed
    }

    /// Pending payments that are due to be sent again.
    pub fn due_for_resend(&self, now: u64) -> Vec<(String, String)> {
        self.pending()
            .filter(|s| now.saturating_sub(s.last_send) >= RESEND_EVERY && now.saturating_sub(s.time) < 7 * 86_400)
            .map(|s| (s.txid.clone(), s.hex.clone()))
            .collect()
    }

    pub fn mark_sent(&mut self, txid: &str, now: u64) {
        if let Some(s) = self.sent.iter_mut().find(|s| s.txid == txid) {
            s.last_send = now;
        }
    }

    pub fn abandon(&mut self, txid: &str) {
        if let Some(s) = self.sent.iter_mut().find(|s| s.txid == txid && s.state == State::Pending) {
            s.state = State::Abandoned;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neb_wallet::OwnedUtxo;

    fn utxo(txid: [u8; 32], index: u32) -> OwnedUtxo {
        OwnedUtxo { outpoint: OutPoint { txid, index }, amount: 10, lock_type: 1, lock_data: [0; 32], height: 1, coinbase: false }
    }

    fn sent(spent: [u8; 32], txid: [u8; 32], change: bool) -> Sent {
        Sent {
            txid: hex(&txid),
            hex: "00".into(),
            time: 100,
            inputs: vec![(hex(&spent), 0)],
            recipients: vec![("neb1x".into(), 5)],
            fee: 1,
            change: if change { 4 } else { 0 },
            change_index: change.then_some(1),
            state: State::Pending,
            last_send: 100,
            confirmed_tip: None,
            gone_reads: 0,
        }
    }

    #[test]
    fn pending_payments_reserve_their_coins_until_confirmed() {
        let mut j = Journal::default();
        let (spent, txid) = ([5u8; 32], [6u8; 32]);
        j.add(sent(spent, txid, true));
        assert_eq!(j.reserved().len(), 1);
        let none = BTreeSet::new();
        // the coin is still unspent and the change is not there: pending
        j.update(&Coins { utxos: vec![utxo(spent, 0)], tip: 10 }, &none, &none);
        assert_eq!(j.sent[0].state, State::Pending);
        assert_eq!(j.due_for_resend(100 + RESEND_EVERY).len(), 1);
        assert_eq!(j.due_for_resend(101).len(), 0);
        // the change output appears: confirmed, and the coin is free
        assert!(j.update(&Coins { utxos: vec![utxo(txid, 1)], tip: 11 }, &none, &none));
        assert_eq!(j.sent[0].state, State::Confirmed);
        assert!(j.reserved().is_empty());
    }

    #[test]
    fn gone_coins_alone_do_not_confirm() {
        let mut j = Journal::default();
        let (spent, txid) = ([5u8; 32], [6u8; 32]);
        j.add(sent(spent, txid, false));
        let none = BTreeSet::new();
        // an empty answer, twice: still pending and reserved
        j.update(&Coins { utxos: vec![], tip: 20 }, &none, &none);
        j.update(&Coins { utxos: vec![], tip: 20 }, &none, &none);
        assert_eq!(j.sent[0].state, State::Pending);
        // a read with a lower tip changes nothing
        assert!(!j.update(&Coins { utxos: vec![], tip: 19 }, &none, &none));
        // the third read in a row without evidence: unclear, never confirmed
        j.update(&Coins { utxos: vec![], tip: 21 }, &none, &none);
        assert_eq!(j.sent[0].state, State::Unclear);
        // the node then finds an output to the recipient: confirmed
        let seen: BTreeSet<String> = [hex(&txid)].into();
        j.update(&Coins { utxos: vec![], tip: 22 }, &seen, &none);
        assert_eq!(j.sent[0].state, State::Confirmed);
    }

    #[test]
    fn the_explorer_alone_confirms_nothing_while_the_coins_are_unspent() {
        let mut j = Journal::default();
        let (spent, txid) = ([5u8; 32], [6u8; 32]);
        j.add(sent(spent, txid, false));
        let ex: BTreeSet<String> = [hex(&txid)].into();
        j.update(&Coins { utxos: vec![utxo(spent, 0)], tip: 10 }, &BTreeSet::new(), &ex);
        assert_eq!(j.sent[0].state, State::Pending);
        j.update(&Coins { utxos: vec![], tip: 11 }, &BTreeSet::new(), &ex);
        assert_eq!(j.sent[0].state, State::Confirmed);
    }
}
