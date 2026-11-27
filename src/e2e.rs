//! End-to-end test against a real node of the test network. Runs only when asked:
//!
//! ```text
//! NEBGW_E2E_NODE=http://127.0.0.1:8532 NEBGW_E2E_FROM=miner.txt NEBGW_E2E_TO=second.txt \
//! NEBGW_E2E_PASSWORD_FILE=test-password.txt cargo test --release e2e -- --ignored --nocapture
//! ```
//!
//! It reads two wallet files made by the official `neb-wallet`, pays 1.5 NEB from the first to the second with this
//! wallet's code, checks that the node takes it, that a second payment from the same coins is refused, that the
//! journal keeps those coins out of the next payment, and waits for the block that holds the payment.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::journal::{Journal, Sent, State};
use crate::keyfile::{self, hex};
use crate::net::Http;
use crate::node::{Node, TESTNET_GENESIS};
use crate::tx::{self, Recipient};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

#[test]
#[ignore]
fn e2e_payment_on_the_test_network() {
    let node = Node::new(Http::new(None, true).unwrap(), env("NEBGW_E2E_NODE"));
    let password = Zeroizing::new(std::fs::read_to_string(env("NEBGW_E2E_PASSWORD_FILE")).unwrap().trim().to_string());
    let from_path = PathBuf::from(env("NEBGW_E2E_FROM"));
    let from = keyfile::read_encrypted(&from_path, &password).unwrap();
    let to = keyfile::read_encrypted(&PathBuf::from(env("NEBGW_E2E_TO")), &password).unwrap();
    let keys = from.infos();
    let target = to.infos()[0].clone();

    let chain = node.check_network(TESTNET_GENESIS).unwrap();
    // a mainnet genesis must be refused by the same node
    assert!(node.check_network(crate::node::MAINNET_GENESIS).is_err());

    let coins = node.coins(&keys).unwrap();
    let before_to = node.coins(std::slice::from_ref(&target)).unwrap().total();
    let pool: Vec<_> = coins.utxos.iter().filter(|u| coins.spendable(u)).cloned().collect();
    println!("tip {} spendable {} NEB in {} coins", coins.tip, coins.mature_total() as f64 / 1e8, pool.len());

    let amount = 150_000_000;
    let p = tx::preview(&pool, vec![Recipient { address: target.address.clone(), lock: target.lock, amount }], &keys[0]).unwrap();
    let signed = tx::sign(&p, &from, &from_path, &chain, &keys).unwrap();
    let txid = node.send(&signed.hex).unwrap();
    assert_eq!(txid, signed.txid, "the node reports another txid");
    println!("sent {} fee {} change {}", hex(&txid), p.fee, p.change);

    // the same coins again: the node refuses the second spend
    let again = tx::preview(&pool, vec![Recipient { address: target.address.clone(), lock: target.lock, amount: amount + 1 }], &keys[0]).unwrap();
    assert_eq!(again.inputs, p.inputs);
    let signed2 = tx::sign(&again, &from, &from_path, &chain, &keys).unwrap();
    let refused = node.send(&signed2.hex);
    println!("second spend: {refused:?}");
    assert!(refused.is_err(), "the node took a second spend of the same coins");

    // the journal keeps the coins of the pending payment out of the next one
    let mut journal = Journal::default();
    journal.add(Sent {
        txid: hex(&txid),
        hex: signed.hex.clone(),
        time: crate::journal::now(),
        inputs: p.inputs.iter().map(|u| (hex(&u.outpoint.txid), u.outpoint.index)).collect(),
        recipients: vec![(target.address.clone(), amount)],
        fee: p.fee,
        change: p.change,
        change_index: (p.change > 0).then_some(1),
        state: State::Pending,
        last_send: crate::journal::now(),
        confirmed_tip: None,
        gone_reads: 0,
    });
    let reserved = journal.reserved();
    let free: Vec<_> = pool.iter().filter(|u| !reserved.contains(&u.outpoint)).cloned().collect();
    if let Ok(next) = tx::preview(&free, vec![Recipient { address: target.address.clone(), lock: target.lock, amount }], &keys[0]) {
        assert!(next.inputs.iter().all(|u| !reserved.contains(&u.outpoint)));
    }

    // wait for the block
    let until = Instant::now() + Duration::from_secs(1800);
    loop {
        let c = node.coins(&keys).unwrap();
        let mut seen = BTreeSet::new();
        if node.has_output_of(target.lock, &txid).unwrap() {
            seen.insert(hex(&txid));
        }
        journal.update(&c, &seen, &BTreeSet::new());
        if journal.sent[0].state == State::Confirmed {
            let after_to = node.coins(std::slice::from_ref(&target)).unwrap().total();
            assert_eq!(after_to, before_to + amount);
            println!("confirmed at tip {}", c.tip);
            break;
        }
        assert!(Instant::now() < until, "no block within 30 minutes");
        std::thread::sleep(Duration::from_secs(10));
    }
}
