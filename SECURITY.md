# Security

## How the wallet protects your keys

- **Encrypted key file.** New wallets are always encrypted: Argon2id (64 MiB, 3 passes) and XChaCha20-Poly1305, the
  format of the official `neb-wallet`. The wallet shows roughly how hard the password is to guess; the choice is
  yours. A long password, e.g. four or five random words, protects the file if someone copies it.
- **Keys only when needed.** An unlocked wallet holds public data only (addresses). The key file is decrypted to sign a
  payment or to show a key, and the secret bytes are wiped from memory right after.
- **Password for every payment**, after a review page that shows each recipient, amount, fee and the change.
- **What you see is what you sign.** The signed transaction is decoded again and checked against the review: same
  coins, same outputs in the same order, change to an address of this wallet, inputs = outputs + fee, a fee of at most
  0.01 NEB, every signature verified. The txid the node reports must match.
- **No coin twice.** Coins of a payment that waits for a block are reserved until it is confirmed; the payment is sent
  again every few minutes while it waits.
- **Files.** Key files are written to a temporary file, flushed and renamed (never half written), readable by your user
  only (mode 0600 on Linux; on Windows a protected access list with your user and SYSTEM). A lock keeps a second copy
  of the program from writing the same file. When a key is added, the previous file is kept as `<file>.bak`; changing
  the password removes it.
- **Auto-lock** after 5 minutes to 8 hours without input (or off, by choice). Secret keys are shown only on request, for at most 90 seconds. A key
  goes to the clipboard only when you press Copy; the wallet empties the clipboard after 60 seconds, when it locks and
  when it closes, if the clipboard still holds that key.

## Network

- HTTPS only to other computers (rustls, TLS 1.2/1.3, Mozilla root certificates, host name checked); plain HTTP only to
  this computer. No redirects, timeouts on every request, answers limited to 8 MiB.
- The node must be on the NEB main network (its block 0 is checked) before anything else is read.
- The explorer is a second opinion: when node and explorer disagree about the balance at the same height, the wallet
  warns. What can be spent is decided by the node.
- A SOCKS5 proxy resolves host names on the proxy side (no DNS leak).

## Limits

The wallet trusts the node it asks, like the official `neb-wallet`: a dishonest node can hide coins or show coins that
do not exist (it cannot make the wallet sign anything you did not review, and it cannot spend your coins). The project
node is used over HTTPS.

## Reporting a problem

Please open a GitHub issue without details and ask for a private contact, or use GitHub's private vulnerability
reporting on this repository. Do not post secret keys, wallet files or passwords anywhere.
