# Sviri

A personal player for music you already own. Early development.

- [`docs/spec-v1.md`](docs/spec-v1.md): what v1 is, and what is still open
- `core/`: the library in Rust (scanning, tags, covers, search)
- `sync/`: Wi-Fi sync between desktop and phone ([protocol](docs/sync-protocol.md)), and the phone as a remote control ([design](docs/playback-control.md))
- `lookup/`: finds missing song info online ([how and from whom](docs/online-info.md))
- `firewall/`: lets phones through Windows Firewall
- [`player/`](player/README.md): desktop playback in Rust, on top of libmpv
- [`app/`](app/README.md): the Flutter app, for Windows and Android
- `app/rust/`: the thin bridge between the two
- `update/` and `installer/`: the Windows installer and signed updates ([how to release](docs/releasing.md))

## License

[MPL-2.0](LICENSE): use it for anything. If you distribute changed versions of these files, publish your changes to them under the same license. Libraries we include keep their own licenses.

## Working on the core

```
cargo test
cargo clippy --all-targets --all-features -- -D warnings
cargo bench -p music_core --features stress
```

Each feature is a module that adds `impl Library` methods. Database changes are new entries at the end of `MIGRATIONS` in `core/src/db.rs`. Never edit an entry that has been merged.
