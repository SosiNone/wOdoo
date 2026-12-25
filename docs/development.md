# Developing wOdoo

The [README](../README.md#for-developers) has the quick start and a map of the repository. This page covers testing, releasing and the generated files.

- [Run locally](#run-locally)
- [Verification](#verification)
- [Test attendance changes](#test-attendance-changes)
- [Releasing](#releasing)
- [App icon](#app-icon)
- [README images](#readme-images)
- [License notices](#license-notices)
- [Source provenance](#source-provenance)

## Run locally

Install the Visual Studio C++ build tools and Windows SDK. The pinned Rust toolchain is installed by rustup when needed. Live sign-in requires Microsoft Edge. [GPUI Windows setup](https://gpui.rs/docs/platforms/windows/)

```powershell
task run
```

You can also run `cargo run --release --locked` directly with Cargo.

A fresh start opens **Demo** with fictional data, so you can work on the app without an Odoo server. Development builds never check for updates.

## Verification

```powershell
task check
cargo test --locked --lib windows_odoo_browser_handoff_and_remembered_session -- --ignored
```

`task check` runs `cargo fmt --check`, Clippy with warnings as errors, the tests, and the [license check](#license-notices). Automated tests use fictional records, a simulated serial link, and a local HTTP fixture. The ignored test launches headless Edge with a temporary profile to check session handoff, remembered sign-in, and cleanup on cancellation.

For a physical smoke test, connect the board in Demo and check both button directions, prompt timeout, short taps, the beacon, Windows lock, and reconnect after unplugging. The [board guide](odoo-display.md#verification) covers the firmware checks.

Build the Windows executable with `task build-release`. It links the C runtime statically, so it runs on a PC without the Visual C++ redistributable.

## Test attendance changes

Use Demo for development, or use an approved Odoo 19 staging database for end-to-end checks with a normal staff account. Staging uses a separate Edge profile. The launch URL is fixed for that run.

```powershell
cargo run --locked --features staging-punches -- --staging https://staging.example.com
```

Confirm that each check-in and check-out produces a single intended change in Odoo. A write uses Odoo's toggle endpoint. If Odoo's response is lost, refresh and verify the actual status before taking another action.

Keep work URLs, real attendance records, browser profiles, and authentication material out of the repository.

## Releasing

Ask Claude to **create a release**, or to **create a draft release** to stop before publishing. The `create-release` skill in `.claude/skills` picks the version, writes the dated `CHANGELOG.md` section, runs the checks, and tags `vX.Y.Z` on main. The tag runs `.github/workflows/release.yml`, which builds a draft release on GitHub. The skill then checks the draft and publishes it. Running that workflow by hand is a dry run: it packages the current version and creates no release.

The release tasks need the .NET 10 SDK for Velopack's `vpk`, which `dotnet-tools.json` pins and `dotnet tool restore` installs, and cargo-about for the license notices:

```powershell
cargo install cargo-about --locked --version 0.9.3 --features cli
```

- `task release-package` builds wOdoo and writes `wOdoo-Setup.exe`, `wOdoo-Portable.exe` (the packaged `wodoo.exe` itself), the update package and feed, and `SHA256SUMS.txt` to `target/release-assets`. It needs a dated `CHANGELOG.md` section for the version. Add `-- -Preview` to package without one.
- `task release-verify` checks those files, and `task release-tools-check` tests the release script offline.

To try an update locally, install one version with its `wOdoo-Setup.exe`, then package a higher version into another folder with `task release-package -- -Preview -Directory target/release-next`. Start the installed `wodoo.exe` with the `WODOO_UPDATE_FEED` environment variable set to that folder.

## App icon

The last stroke of the **w** doubles as a checkmark and points through the open ring at two o’clock. The ring echoes the daily progress dial. The navy background keeps the mark legible in both light and dark themes.

The window and the Windows icon share two SVG files in `assets/icon`. The small version (`wodoo-small.svg`) has stronger strokes and a wider opening for sizes up to 24 pixels. Larger sizes use `wodoo.svg`. GPUI renders them at the monitor’s pixel density. `build.rs` embeds `wodoo.ico` for Explorer and the taskbar, and the installer uses the same file. After changing either SVG, rebuild the icon with headless Edge.

```powershell
powershell -File assets/icon/render.ps1
```

## README images

The images are in `docs/images`. The dashboard screenshots show Demo in the light and dark themes, so they contain only fictional data. Keep it that way when you replace them.

The cats are the board's own OLED frames. After changing the cat, rebuild them with Node:

```powershell
node scripts/readme-cats.mjs
```

## License notices

The license and `THIRD-PARTY-NOTICES.html` are built into `wodoo.exe`, so the portable exe carries them, and **Settings → About** opens both. The installer also puts copies beside `wodoo.exe`. The notices list every Rust crate in the build with its license text and source link, plus the Rust standard library, Velopack and the fonts.

`task licenses` rebuilds the notices into `target/licenses` with cargo-about. It fails when a dependency uses a license that `about.toml` does not accept, so a new license is reviewed before it ships. `task build-release` runs it and embeds the result through the `WODOO_NOTICES` variable; other builds embed a short placeholder, and the release check rejects a package without the real notices.

## Source provenance

The Odoo transport, balance calculation, and dedicated Edge sign-in were ported from the attendance integration in wterm at commit `21ea38a7369e`. The Windows PC activity sampler and reminder behavior come from wterm commit `68e78ebd4067`. The Doodoo USB protocol and host behavior come from wterm commit `823498d35e72`. The board project, firmware, and tools moved from wterm at commit `f98af154d3e5`. KiCad asset notices are in the [board project](../hardware/odoo_display_rev_1.0.0/NOTICE.md).

The ported wterm code is the author's own work and is licensed with the rest of wOdoo. No Odoo source code is copied: wOdoo only calls Odoo's web endpoints. The visual style takes loose cues from Zed. The bundled IBM Plex Sans and Lilex fonts in `assets/fonts` are unmodified and under the SIL Open Font License, with license texts beside them.
