# Tether

- `README.md` says how to build, check and release.
- `sh scripts/check.sh` runs every test without opening a window. It takes two to three minutes. Its speed test fails when the machine is busy; run it again when it is calm.
- A new Tauri command must be listed in `src-tauri/src/app.rs`, `src-tauri/build.rs` and `src-tauri/capabilities/default.json`.
- Window tests take the person's focus, so ask first.
- This repository is public: no names, addresses, machines or projects of anybody in code, fixtures or commits.
- Never read or copy a login. Never answer Claude for the person.
