# GB NEB Wallet

A desktop wallet for **NEB (Neural Engine Byte)** on Windows and Linux: create or restore a wallet, see your balance,
receive with a QR code, send with a review of every payment.

Keys, key file encryption, coin selection, signing and the transaction format come from the official `neb-wallet`
library of NEB 1.0.11. Wallet files of the official command-line `neb-wallet` open here, and the other way round.

## Use

1. Download the program for your system from the releases and check it (below). Windows 10 or 11, 64 bit:
   `gb-neb-gui-wallet-<version>-windows-x86_64.exe`. Linux x86_64 with glibc 2.39 or newer (Ubuntu 24.04, Debian 13,
   Fedora 40 or later): `gb-neb-gui-wallet-<version>-linux-x86_64.tar.gz`.
2. Start it: on Windows the `.exe` itself; on Linux unpack the archive and start `neb-gui-wallet`.
3. **Create a new wallet**, choose a strong password, then write the key down when the wallet shows it. Or open an
   existing wallet file, or restore one from its secret key.
4. **Receive**: give your `neb1…` address or let the sender scan the QR code. Mining pools pay to the same address.
5. **Send**: enter the address and the amount, check the review page line by line, enter your password.

Keep a copy of the wallet file and its password, and the written key, in a safe place. Nobody can recover a lost
password or key.

## Verify a download

```
sha256sum -c --ignore-missing SHA256SUMS
```

On Windows: `Get-FileHash .\gb-neb-gui-wallet-<version>-windows-x86_64.exe -Algorithm SHA256` and compare with
`SHA256SUMS`.

## Connections

- **Node**: the public node of the NEB project, `https://rpc.neuralenginebyte.org` (HTTPS only). It sees your IP address
  and the addresses you ask about, never a key.
- **Explorer** (history, can be switched off): `https://neb.explorer.army`.
- Optional SOCKS5 proxy, e.g. Tor (`127.0.0.1:9050`).

Nothing else is contacted: no telemetry, no update checks.

## Build from source

Rust 1.89 or later and a C compiler (the NEB chain code compiles a small C reference).

```
cargo build --release
```

Windows from Linux: `cargo build --release --target x86_64-pc-windows-gnu` (needs `mingw-w64`).

## License

Apache-2.0, see [LICENSE](LICENSE). Fonts: SIL Open Font License 1.1, see [NOTICE](NOTICE). The libraries built into
the program: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). The program shows all three under "Licences".
Security details and how to report a problem: [SECURITY.md](SECURITY.md).
