# Rigview

A fast, open-source control panel for your PC: live system stats, disk usage, file search and cleanup, in one lightweight native app written in Rust.

> **Status: v0.1 in progress.** Home, Storage and Quick actions work in a first version. There's no ready-made download yet, so for now you build it from source (see below).

## What it will do

| Page | What it does |
|------|--------------|
| **Home** | Live CPU, memory, disk, network and temperature stats, free space per drive, quick-launch buttons |
| **Storage** | See what's using your disk, search every file instantly, and clean up duplicates, old installers, caches and big forgotten files |
| **Apps & processes** | What's running, what's heavy, and which apps start with Windows |
| **Quick actions** | Your own buttons for apps, folders, power plan, Wi-Fi, volume and more |
| **AI helper** | Ask "why is my PC slow?" or "what's filling my drive?" (off by default, bring your own API key) |

## Roadmap

- [ ] **v0.1:** Home, Storage and Quick actions
- [ ] **v0.2:** Apps & processes
- [ ] **v0.3:** AI helper
- [ ] Later: macOS and Linux support

Windows comes first. The code keeps Windows-only parts separate so other platforms can be added.

## Promises

- **No telemetry.** Rigview never phones home.
- **Nothing is permanently deleted.** Cleanup always goes to the Recycle Bin, and you see a preview first.
- **No surprise system changes.** Anything that changes Windows asks you first, and nothing runs as admin unless you choose to.
- **AI is opt-in.** It is off until you turn it on, and Rigview shows what it would send before sending it.

## Building from source

You need [Rust](https://rustup.rs).

```sh
git clone https://github.com/c00kiezz/rigview
cd rigview
cargo run
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution you submit for inclusion in Rigview shall be dual licensed as above, without any additional terms or conditions.
