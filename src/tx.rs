//! Payments, in three steps that the user sees as one:
//!
//! 1. `preview` chooses the coins and the fee without any key, with the algorithm of the official `neb_wallet::pay`
//!    (largest coins first, fee 0.0001 NEB or one base unit per byte, change below 0.00001 NEB to the fee). The
//!    review page shows this.
//! 2. `sign` lets the official library build and sign the payment from the same coins, and refuses the result unless
//!    it is exactly the preview.
//! 3. `check_signed` decodes the signed bytes again and checks every output, the change, the inputs, the fee and every
//!    signature before anything is sent: what the user approved is what goes to the network.

use std::path::Path;

use neb_chain::Transaction;
use neb_chain::tx::{LOCK_MULTISIG, LOCK_SINGLE, TxIn, TxOut};
use neb_wallet::{FEE, OwnedUtxo, Selection, select};

use crate::keyfile::{KeyInfo, Secrets, hex};

/// The node's mempool takes no output below this (spec/node.md section 8.3, release 1.0.9).
pub const MIN_OUTPUT: u64 = 522;
/// No payment of this wallet pays more fee than 0.01 NEB. The largest possible payment (255 inputs) pays about 0.00035.
pub const MAX_FEE: u64 = 1_000_000;
/// Recipients of one payment in this wallet (the chain allows 254).
pub const MAX_RECIPIENTS: usize = 16;
/// Inputs of one transaction (spec/node.md section 5.4).
const MAX_INPUTS: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub address: String,
    pub lock: [u8; 32],
    pub amount: u64,
}

/// The payment as the review page shows it.
#[derive(Debug, Clone)]
pub struct Preview {
    pub recipients: Vec<Recipient>,
    /// The coins that were offered (spendable, not reserved by a payment that waits for a block).
    pub pool: Vec<OwnedUtxo>,
    pub inputs: Vec<OwnedUtxo>,
    pub fee: u64,
    pub change: u64,
    pub change_lock: [u8; 32],
    pub change_address: String,
    pub size: usize,
}

impl Preview {
    pub fn total_to_recipients(&self) -> u64 {
        self.recipients.iter().map(|r| r.amount).sum()
    }
    #[cfg(test)]
    pub fn total_inputs(&self) -> u64 {
        self.inputs.iter().map(|u| u.amount).sum()
    }
}

/// A payment that passed every check and can be sent.
#[derive(Debug, Clone)]
pub struct Signed {
    pub hex: String,
    pub txid: [u8; 32],
    pub preview: Preview,
}

fn witness_len(lock_type: u8) -> usize {
    // type 1: public key (32) + signature (64); 1-of-1 multisig: m, n, public key, key index, signature
    if lock_type == LOCK_MULTISIG { 99 } else { 96 }
}

/// The transaction of `selection` with placeholder witnesses of the real length: its encoding has the size of the
/// signed transaction.
fn unsigned(selection: &Selection, payments: &[([u8; 32], u64)], change_lock: [u8; 32]) -> Transaction {
    let inputs = selection
        .inputs
        .iter()
        .map(|u| TxIn { prev_txid: u.outpoint.txid, prev_index: u.outpoint.index, witness: vec![0; witness_len(u.lock_type)] })
        .collect();
    let mut outputs: Vec<TxOut> =
        payments.iter().map(|&(lock_data, amount)| TxOut { amount, lock_type: LOCK_SINGLE, lock_data }).collect();
    if selection.change > 0 {
        outputs.push(TxOut { amount: selection.change, lock_type: LOCK_SINGLE, lock_data: change_lock });
    }
    Transaction { version: 1, inputs, outputs }
}

fn payments_of(recipients: &[Recipient]) -> Vec<([u8; 32], u64)> {
    recipients.iter().map(|r| (r.lock, r.amount)).collect()
}

fn check_recipients(recipients: &[Recipient]) -> Result<u64, String> {
    if recipients.is_empty() {
        return Err("no recipient".into());
    }
    if recipients.len() > MAX_RECIPIENTS {
        return Err(format!("at most {MAX_RECIPIENTS} recipients"));
    }
    let mut total = 0u64;
    for r in recipients {
        if r.amount < MIN_OUTPUT {
            return Err(format!("{}: the network takes no payment below {MIN_OUTPUT} base units (0.00000522 NEB)", r.address));
        }
        total = total.checked_add(r.amount).ok_or("the amounts are too large")?;
    }
    Ok(total)
}

/// Chooses the coins and the fee as `neb_wallet::pay` does, without keys.
pub fn preview(pool: &[OwnedUtxo], recipients: Vec<Recipient>, change: &KeyInfo) -> Result<Preview, String> {
    let target = check_recipients(&recipients)?;
    let payments = payments_of(&recipients);
    let mut fee = FEE;
    for _ in 0..8 {
        let selection = select(pool, target, fee).map_err(|e| match e {
            neb_wallet::SelectError::Insufficient { available, needed } => format!(
                "not enough spendable coins: {} NEB available, {} NEB needed with the fee",
                neb_wallet::format_amount(available),
                neb_wallet::format_amount(needed)
            ),
            neb_wallet::SelectError::TooManyInputs => {
                "the payment would need more than 255 coins: send a smaller amount first".to_string()
            }
            neb_wallet::SelectError::ZeroTarget => "the amount is zero".to_string(),
        })?;
        let size = unsigned(&selection, &payments, change.lock).encode().len();
        if selection.fee >= size as u64 {
            if selection.fee > MAX_FEE {
                return Err("the fee would be above 0.01 NEB: refused".into());
            }
            return Ok(Preview {
                recipients,
                pool: pool.to_vec(),
                inputs: selection.inputs,
                fee: selection.fee,
                change: selection.change,
                change_lock: change.lock,
                change_address: change.address.clone(),
                size,
            });
        }
        fee = size as u64;
    }
    Err("the fee of the payment did not settle".into())
}

/// The largest amount that one recipient can get from `pool`: every coin (the 255 largest at most) minus the fee.
///
/// The fee is that of the transaction with a change output: `neb_wallet::pay` first tries the fixed fee, which leaves
/// a change output, and the size of that transaction becomes the fee of its next round. With this fee the next round
/// has no change, and its smaller size is covered.
pub fn max_amount(pool: &[OwnedUtxo]) -> Option<u64> {
    let mut coins = pool.to_vec();
    coins.sort_by(|a, b| b.amount.cmp(&a.amount).then(a.outpoint.cmp(&b.outpoint)));
    coins.truncate(MAX_INPUTS);
    let total: u64 = coins.iter().map(|u| u.amount).sum();
    let selection = Selection { inputs: coins, target: 0, fee: 0, change: 1 };
    let size = unsigned(&selection, &[([0; 32], total)], [0; 32]).encode().len() as u64;
    let fee = size.max(FEE);
    total.checked_sub(fee).filter(|&a| a >= MIN_OUTPUT)
}

/// Signs the previewed payment with the official library and checks the result.
pub fn sign(preview: &Preview, secrets: &Secrets, path: &Path, chain_id: &[u8; 32], keys: &[KeyInfo]) -> Result<Signed, String> {
    if !keys.iter().any(|k| k.lock == preview.change_lock) {
        return Err("the change would not go to this wallet: refused".into());
    }
    let wallet = secrets.sign_wallet(path);
    let infos = secrets.infos();
    if infos.as_slice() != keys {
        return Err("the wallet file holds other keys than the open wallet: open it again".into());
    }
    let payments = payments_of(&preview.recipients);
    let (tx, selection) =
        neb_wallet::pay(&wallet.0, &preview.pool, &payments, chain_id, preview.change_lock).map_err(|e| e.to_string())?;
    drop(wallet);
    if selection.inputs != preview.inputs || selection.fee != preview.fee || selection.change != preview.change {
        return Err("the signed payment differs from the review: nothing was sent".into());
    }
    check_signed(&tx.encode(), preview, chain_id, keys)
}

/// Decodes the signed bytes and checks them against the preview, the wallet's keys and the consensus signature check.
pub fn check_signed(bytes: &[u8], preview: &Preview, chain_id: &[u8; 32], keys: &[KeyInfo]) -> Result<Signed, String> {
    let tx = Transaction::decode(bytes).map_err(|e| format!("the signed payment does not decode: {e}"))?;
    if tx.encode() != bytes {
        return Err("the signed payment does not encode back to the same bytes".into());
    }
    if bytes.len() != preview.size {
        return Err("the signed payment has another size than the review".into());
    }
    // inputs: exactly the previewed coins, in order, each one of the wallet's
    if tx.inputs.len() != preview.inputs.len() {
        return Err("the signed payment spends other coins than the review".into());
    }
    for (i, (input, coin)) in tx.inputs.iter().zip(&preview.inputs).enumerate() {
        if input.prev_txid != coin.outpoint.txid || input.prev_index != coin.outpoint.index {
            return Err("the signed payment spends other coins than the review".into());
        }
        let ours = keys.iter().any(|k| match coin.lock_type {
            LOCK_SINGLE => k.lock == coin.lock_data,
            LOCK_MULTISIG => k.multisig_lock == coin.lock_data,
            _ => false,
        });
        if !ours {
            return Err("a coin of the payment is not the wallet's".into());
        }
        tx.check_witness(chain_id, i as u32, &coin.as_txout()).map_err(|e| format!("a signature does not verify: {e}"))?;
    }
    // outputs: the recipients in order, then the change to the wallet's first key, nothing else
    let n = preview.recipients.len();
    let expected_outputs = n + usize::from(preview.change > 0);
    if tx.outputs.len() != expected_outputs {
        return Err("the signed payment has other outputs than the review".into());
    }
    for (out, r) in tx.outputs.iter().zip(&preview.recipients) {
        if out.lock_type != LOCK_SINGLE || out.lock_data != r.lock || out.amount != r.amount {
            return Err("an output of the signed payment differs from the review".into());
        }
    }
    if preview.change > 0 {
        let c = &tx.outputs[n];
        if c.lock_type != LOCK_SINGLE || c.lock_data != preview.change_lock || c.amount != preview.change {
            return Err("the change of the signed payment differs from the review".into());
        }
        if !keys.iter().any(|k| k.lock == c.lock_data) {
            return Err("the change would not go to this wallet".into());
        }
    }
    // amounts: inputs = outputs + fee, fee within bounds and at least one base unit per byte
    let inputs: u64 = preview.inputs.iter().map(|u| u.amount).sum();
    let outputs = tx.outputs.iter().try_fold(0u64, |s, o| s.checked_add(o.amount)).ok_or("output amounts overflow")?;
    let fee = inputs.checked_sub(outputs).ok_or("the outputs exceed the inputs")?;
    if fee != preview.fee || fee > MAX_FEE || fee < bytes.len() as u64 {
        return Err(format!("unexpected fee {fee}: nothing was sent"));
    }
    Ok(Signed { hex: hex(bytes), txid: tx.txid(), preview: preview.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyfile::Secrets;
    use neb_chain::OutPoint;

    fn coin(key: &KeyInfo, n: u32, amount: u64, coinbase: bool) -> OwnedUtxo {
        OwnedUtxo {
            outpoint: OutPoint { txid: [n as u8 + 1; 32], index: n },
            amount,
            lock_type: LOCK_SINGLE,
            lock_data: key.lock,
            height: 5,
            coinbase,
        }
    }

    fn to(lock: u8, amount: u64) -> Recipient {
        Recipient { address: format!("neb1test{lock}"), lock: [lock; 32], amount }
    }

    #[test]
    fn preview_sign_and_check_agree() {
        let secrets = Secrets::generate();
        let keys = secrets.infos();
        let pool = vec![coin(&keys[0], 0, 5 * neb_chain::COIN, false), coin(&keys[0], 1, 3 * neb_chain::COIN, true)];
        let p = preview(&pool, vec![to(9, 4 * neb_chain::COIN), to(8, 100_000)], &keys[0]).unwrap();
        assert_eq!(p.inputs.len(), 1);
        assert_eq!(p.fee, FEE);
        assert_eq!(p.change, 5 * neb_chain::COIN - 4 * neb_chain::COIN - 100_000 - FEE);
        let chain = [3u8; 32];
        let s = sign(&p, &secrets, Path::new("w"), &chain, &keys).unwrap();
        let bytes: Vec<u8> = (0..s.hex.len() / 2).map(|i| u8::from_str_radix(&s.hex[2 * i..2 * i + 2], 16).unwrap()).collect();
        assert_eq!(bytes.len(), p.size);
        // a changed output is caught
        let mut other = p.clone();
        other.recipients[0].amount += 1;
        assert!(check_signed(&bytes, &other, &chain, &keys).is_err());
        // another chain id breaks every signature
        assert!(check_signed(&bytes, &p, &[4u8; 32], &keys).is_err());
        // keys of another wallet are refused
        let stranger = Secrets::generate().infos();
        assert!(check_signed(&bytes, &p, &chain, &stranger).is_err());
    }

    #[test]
    fn small_and_too_large_payments_are_refused() {
        let secrets = Secrets::generate();
        let keys = secrets.infos();
        let pool = vec![coin(&keys[0], 0, 1_000_000, false)];
        assert!(preview(&pool, vec![to(9, 521)], &keys[0]).is_err());
        assert!(preview(&pool, vec![to(9, 2_000_000)], &keys[0]).is_err());
        assert!(preview(&pool, vec![], &keys[0]).is_err());
    }

    #[test]
    fn max_amount_spends_everything() {
        let secrets = Secrets::generate();
        let keys = secrets.infos();
        let pool: Vec<OwnedUtxo> = (0..120).map(|n| coin(&keys[0], n, 100_000_000, false)).collect();
        let max = max_amount(&pool).unwrap();
        let p = preview(&pool, vec![to(9, max)], &keys[0]).unwrap();
        assert_eq!(p.change, 0);
        assert_eq!(p.inputs.len(), 120);
        assert_eq!(p.total_inputs(), max + p.fee);
        assert!(p.fee > FEE, "120 inputs make the size the fee");
        let s = sign(&p, &secrets, Path::new("w"), &[1; 32], &keys).unwrap();
        assert_eq!(s.preview.fee, p.fee);
        assert_eq!(max_amount(&[coin(&keys[0], 0, 10_000, false)]), None);
    }

    #[test]
    fn change_must_belong_to_the_wallet() {
        let secrets = Secrets::generate();
        let keys = secrets.infos();
        let pool = vec![coin(&keys[0], 0, 5 * neb_chain::COIN, false)];
        let stranger = &Secrets::generate().infos()[0];
        let p = preview(&pool, vec![to(9, neb_chain::COIN)], stranger).unwrap();
        assert!(sign(&p, &secrets, Path::new("w"), &[1; 32], &keys).is_err());
    }
}
