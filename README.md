# wOdoo

wOdoo is a Windows 11 x64 attendance client for Odoo 19, built in Rust with GPUI. It shows whether you are checked in, your local check-in time, hours worked today, and the remaining extra-hours balance. Attendance controls are available in Demo mode and in explicitly configured staging builds.

## Run locally

Install the Visual Studio C++ build tools and Windows SDK. The pinned Rust toolchain is installed by rustup when needed. Live sign-in requires Microsoft Edge. [GPUI Windows setup](https://gpui.rs/docs/platforms/windows/)

```powershell
task run
```

You can also run `cargo run --release --locked` directly with Cargo.

A fresh install opens in **Demo** with fictional data. Use **Tab** and **Shift+Tab** to move between controls, **Enter** or **Space** to activate a focused button, **Ctrl+R** to refresh, **Ctrl+B** to ask to check in or out where enabled, **Ctrl+,** to open settings, and **Escape** to cancel or close settings.

Today's worked time is shown against a daily target, 8:30 by default. Change it in **Settings** (the gear in the title bar). The window follows the Windows light or dark app setting.

The status bar shows PC activity in every mode, including while signed out. wOdoo checks the current Windows session once a second while the window is visible and shows **PC idle** after 10 seconds without input. A long read or call can show as idle. Activity readings stay in memory on this PC. Detection is on by default. Toggle it in **Settings** or press **Alt+A**. The preference is saved on this PC.

If Odoo allows web attendance and confirms you are checked out, recent PC input shows a check-in reminder. In Work it directs you to check in through Odoo. In Staging you can use the existing **Check in** button. The reminder clears after 30 idle seconds or 30 seconds without a valid reading. Activity detection leaves attendance and worked time under the existing Odoo controls.

## Read-only work pilot

1. Choose **Connect to work**, enter the root HTTPS URL of your Odoo server, and choose **Sign in with Edge**.
2. Complete your regular sign-in in the dedicated Edge window. Check the displayed employee and company.
3. Compare attendance status, worked time, and the extra-hours balance with wterm for the same account. Use **Refresh** to compare readings taken around the same time.

The work connection is read-only. The balance shows signed remaining compensable overtime through yesterday, after Odoo's time-off deductions and reservations, using the employee's Odoo timezone. Some Odoo installations lack the Time Off integration or the required read permissions. In that case, the balance displays **Unavailable** or retains the last reading marked **Stale**.

wOdoo stores the server URL and its settings (`preferences.json`) under `%LOCALAPPDATA%\wOdoo` with an `%APPDATA%` fallback. Its dedicated Edge profile stays in that directory and can remember sign-in according to your organization's browser policy. The HTTP client keeps the Odoo session in process memory. **Disconnect**, in Settings, clears the app session.

## Test attendance changes

Use Demo for development, or use an approved Odoo 19 staging database for end-to-end checks with a normal staff account. Staging uses a separate Edge profile. The launch URL is fixed for that run.

```powershell
cargo run --locked --features staging-punches -- --staging https://staging.example.com
```

Confirm that each check-in and check-out produces a single intended change in Odoo. A write uses Odoo's toggle endpoint. If Odoo's response is lost, refresh and verify the actual status before taking another action. Keep the pilot read-only until staging validation and rollout approval are complete.

## Verification

```powershell
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
cargo test --locked --lib windows_odoo_browser_handoff_and_remembered_session -- --ignored
```

Automated tests use fictional records and a local HTTP fixture. The ignored test launches headless Edge with a temporary profile to check session handoff, remembered sign-in, and cleanup on cancellation. The default Windows pilot executable can be built with `cargo build --locked --release`.

## App icon

The icon shows an IBM Plex Sans **w** inside a thick ring, in the dark theme's colours. The ring nods to the "o" in Odoo's logo but does not copy it. Odoo's name and logo are its trademarks, so check its trademark guidelines before a public release. The icon's sources are in `assets/icon`: `wodoo.svg` for 32 px and larger, and `wodoo-small.svg`, aligned to a 16 px grid, for 16 to 24 px. `build.rs` embeds `wodoo.ico` as icon resource 1. Explorer shows it for the executable, and GPUI uses it for the window and the taskbar. The title bar draws the same mark in the current theme. After changing an SVG, rebuild the `.ico` with headless Edge:

```powershell
powershell -File assets/icon/render.ps1
```

## Source provenance

The Odoo transport, balance calculation, and dedicated Edge sign-in were ported from the attendance integration in wterm at commit `21ea38a7369e`. The Windows PC activity sampler and reminder behavior come from wterm commit `68e78ebd4067`. The GPUI desktop and pilot controls live in this project.

The visual style takes loose cues from Zed. The bundled IBM Plex Sans and Lilex fonts in `assets/fonts` are under the SIL Open Font License, with license texts beside them. Review the ported code's licensing and choose the project license before public release. Keep work URLs, real attendance records, browser profiles, and authentication material out of the repository.
