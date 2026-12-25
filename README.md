# wOdoo

wOdoo is a Windows 11 x64 attendance client for Odoo 19, built in Rust with GPUI. It shows whether you are checked in, your local check-in time, hours worked today, when you can finish, and your total overtime balance. Check in and out from the app or the optional Doodoo USB display.

wOdoo is an independent project, not affiliated with or endorsed by Odoo S.A. Odoo is a trademark of Odoo S.A.

## Install

Download [wOdoo-Setup.exe](https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Setup.exe) and run it. It installs wOdoo for your Windows account in `%LOCALAPPDATA%\wOdooApp`, without administrator rights, adds Start menu and desktop shortcuts, and starts the app. The installer is not code-signed yet, so Windows SmartScreen may say **Windows protected your PC**. Choose **More info**, then **Run anyway**. You see this only for the first download.

Installed copies update themselves. wOdoo checks GitHub Releases when it starts and every 6 hours, and downloads a new version in the background. The status bar then shows **Update X ready**, and the update installs the next time wOdoo starts. **Settings → About** shows the version and the update status, with **Check now** and **Restart to update**.

To uninstall, use Windows **Settings → Apps → Installed apps**. Your settings and the Edge sign-in profile in `%LOCALAPPDATA%\wOdoo` are kept for a reinstall. Delete that folder to remove them too.

To use wOdoo without installing it, download [wOdoo-Portable.exe](https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Portable.exe) and run it from any folder. It is the whole app in one file and keeps its settings in `%LOCALAPPDATA%\wOdoo`, like the installed app. It doesn't update itself: **Settings → About → Latest version** opens the download page. SmartScreen may warn again for each new download.

## Run locally

Install the Visual Studio C++ build tools and Windows SDK. The pinned Rust toolchain is installed by rustup when needed. Live sign-in requires Microsoft Edge. [GPUI Windows setup](https://gpui.rs/docs/platforms/windows/)

```powershell
task run
```

You can also run `cargo run --release --locked` directly with Cargo.

wOdoo opens **Work** when you have a saved Odoo server. A fresh install opens **Demo** with fictional data. Choose **Connect to work** to set up your server. To try Demo again, choose **Settings → Demo mode → Open demo**. This keeps your saved server and lets you return to Work at any time.

Use **Tab** and **Shift+Tab** to move between controls, **Enter** or **Space** to activate a focused button, **Ctrl+R** to refresh, **Ctrl+B** to ask to check in or out where enabled, **Ctrl+,** to open settings, and **Escape** to cancel or close settings.

The dashboard shows completed hours and minutes alongside your daily target, 8:30 by default. Each mark on the dial represents one percentage point. Once you reach the target, the dial stays full and the percentage and extra time keep counting. Select the pencil beside the target to edit it, or open **Settings** with the gear in the title bar.

**Leave at** estimates when you'll reach your target if you stay checked in or check in now. Once you reach it, the estimate changes to **Now** while you're checked in or **Done** after you check out. If the reading is stale, refresh to get a new estimate.

**Settings → Appearance** follows Windows by default. Choose **Light** or **Dark** to keep wOdoo in that theme. Appearance and PC activity changes save immediately on this PC. For a new daily target, choose **Save** or press **Enter** in the field.

The status bar shows PC activity in every mode, including while signed out. wOdoo checks the current Windows session once a second while the window is visible or the display is enabled. It shows **PC idle** after 10 seconds without input. A long read or call can show as idle. Activity readings stay in memory on this PC. Detection is on by default. Toggle it in **Settings** or press **Alt+A**. The preference is saved on this PC.

If Odoo allows web attendance and confirms you are checked out, recent PC input shows a check-in reminder in the status bar. The reminder clears after 30 idle seconds or 30 seconds without a valid reading. Use **Check in** when you are ready to start. Hover over a long status bar warning to read it in full.

## Connect to Work

1. Choose **Connect to work**, enter the root HTTPS URL of your Odoo server, and choose **Sign in with Edge**.
2. Complete your regular sign-in in the dedicated Edge window. Check the displayed employee and company.
3. Use **Check in**, **Check out**, or **Ctrl+B** when Odoo allows web attendance. Confirm the action in wOdoo.

**Total overtime** shows signed remaining compensable overtime through yesterday, after Odoo's time-off deductions and reservations, using the employee's Odoo timezone. Some Odoo installations lack the Time Off integration or the required read permissions. In that case, the balance displays **Unavailable** or retains the last reading marked **Stale**.

wOdoo stores the server URL and its settings (`preferences.json`) under `%LOCALAPPDATA%\wOdoo` with an `%APPDATA%` fallback. Its dedicated Edge profile stays in that directory and can remember sign-in according to your organization's browser policy. The HTTP client keeps the Odoo session in process memory. **Disconnect**, in Settings, clears the app session.

## Doodoo USB display

1. Plug in the Doodoo rev 1.0.0 board with a USB data cable. See the [board and firmware guide](docs/odoo-display.md) for setup and flashing. The same board also works with wterm.
2. Use **Connect** in the main screen's **Odoo display** row or press **Ctrl+D**. wOdoo connects to the remembered board or the only eligible Espressif device and shows its status in the row. When a choice is needed, wOdoo opens **Settings → Odoo display**. Use that section to switch boards, see connection errors, or forget a board. wOdoo reconnects to the enabled board across restarts and COM port changes.
3. In Demo, Work, or Staging, hold the board's button for about 800 ms to ask to check in or out. Release it, then press again within two seconds to confirm. A short tap outside a prompt makes the cat react. Demo uses fictional attendance.
4. If the board asks for GPS consent, open wOdoo and choose **Continue without GPS** or **Cancel**. On older builds of the firmware, the OLED may say **Open Odoo in wterm**. Use the app connected to the board.

The cat follows one-second PC activity samples, even when wOdoo is minimized or signed out. If activity detection is off, the cat follows attendance status. The optional beacon turns on after five seconds of continuous PC use while checked out and clears at the first quiet sample. The onboard LED shows attendance and connection status. Locking Windows cancels the board prompt, clears the beacon, and turns the LED teal.

The board reports its firmware version over USB. **Settings → Odoo display** shows **old firmware** if the reported version is below the version this wOdoo build expects, or if the board stays silent for 12 seconds after the first frame. Run the flash command shown there from your wOdoo checkout.

One app can use the COM port at a time. Choose **Disconnect** in the display row or press **Ctrl+D**, then wait for the port to be released before using wterm, a serial monitor, or the flasher. wOdoo stores the display's enabled state and USB identity in `odoo-display.json` beside its app preferences.

## Test attendance changes

Use Demo for development, or use an approved Odoo 19 staging database for end-to-end checks with a normal staff account. Staging uses a separate Edge profile. The launch URL is fixed for that run.

```powershell
cargo run --locked --features staging-punches -- --staging https://staging.example.com
```

Confirm that each check-in and check-out produces a single intended change in Odoo. A write uses Odoo's toggle endpoint. If Odoo's response is lost, refresh and verify the actual status before taking another action.

## Verification

```powershell
task check
cargo test --locked --lib windows_odoo_browser_handoff_and_remembered_session -- --ignored
```

`task check` runs `cargo fmt --check`, Clippy with warnings as errors, the tests, and the license check (see [License](#license)). Automated tests use fictional records, a simulated serial link, and a local HTTP fixture. For a physical smoke test, connect the board in Demo and check both button directions, prompt timeout, short taps, the beacon, Windows lock, and reconnect after unplugging. The ignored test launches headless Edge with a temporary profile to check session handoff, remembered sign-in, and cleanup on cancellation. Build the Windows executable with `task build-release`. It links the C runtime statically, so it runs on a PC without the Visual C++ redistributable.

## Releasing

Ask Claude to **create a release**, or to **create a draft release** to stop before publishing. The `create-release` skill in `.claude/skills` picks the version, writes the dated `CHANGELOG.md` section, runs the checks, and tags `vX.Y.Z` on main. The tag runs `.github/workflows/release.yml`, which builds a draft release on GitHub. The skill then checks the draft and publishes it. Running that workflow by hand is a dry run: it packages the current version and creates no release.

The release tasks need the .NET 10 SDK for Velopack's `vpk`, which `dotnet-tools.json` pins and `dotnet tool restore` installs, and cargo-about for the license notices:

```powershell
cargo install cargo-about --locked --version 0.9.3 --features cli
```

- `task release-package` builds wOdoo and writes `wOdoo-Setup.exe`, `wOdoo-Portable.exe` (the packaged `wodoo.exe` itself), the update package and feed, and `SHA256SUMS.txt` to `target/release-assets`. It needs a dated `CHANGELOG.md` section for the version. Add `-- -Preview` to package without one.
- `task release-verify` checks those files, and `task release-tools-check` tests the release script offline.

To try an update locally, install one version with its `wOdoo-Setup.exe`, then package a higher version into another folder with `task release-package -- -Preview -Directory target/release-next`. Start the installed `wodoo.exe` with the `WODOO_UPDATE_FEED` environment variable set to that folder. Development builds never check for updates.

## App icon

The last stroke of the **w** doubles as a checkmark and points through the open ring at two o’clock. The ring echoes the daily progress dial. The navy background keeps the mark legible in both light and dark themes.

The window and the Windows icon share two SVG files in `assets/icon`. The small version (`wodoo-small.svg`) has stronger strokes and a wider opening for sizes up to 24 pixels. Larger sizes use `wodoo.svg`. GPUI renders them at the monitor’s pixel density. `build.rs` embeds `wodoo.ico` for Explorer and the taskbar, and the installer uses the same file. After changing either SVG, rebuild the icon with headless Edge.

```powershell
powershell -File assets/icon/render.ps1
```

## Source provenance

The Odoo transport, balance calculation, and dedicated Edge sign-in were ported from the attendance integration in wterm at commit `21ea38a7369e`. The Windows PC activity sampler and reminder behavior come from wterm commit `68e78ebd4067`. The Doodoo USB protocol and host behavior come from wterm commit `823498d35e72`. The board project, firmware, and tools moved from wterm at commit `f98af154d3e5`. KiCad asset notices are in the [board project](hardware/odoo_display_rev_1.0.0/NOTICE.md).

The ported wterm code is the author's own work and is licensed with the rest of wOdoo. No Odoo source code is copied: wOdoo only calls Odoo's web endpoints. The visual style takes loose cues from Zed. The bundled IBM Plex Sans and Lilex fonts in `assets/fonts` are unmodified and under the SIL Open Font License, with license texts beside them. Keep work URLs, real attendance records, browser profiles, and authentication material out of the repository.

## License

wOdoo is released under the [MIT License](LICENSE). Its dependencies keep their own licenses. All are permissive except `serialport`, which is under MPL-2.0, and none is GPL or LGPL. The license and `THIRD-PARTY-NOTICES.html` are built into `wodoo.exe`, so the portable exe carries them, and **Settings → About** opens both. The installer also puts copies beside `wodoo.exe`. The notices list every Rust crate in the build with its license text and source link, plus the Rust standard library, Velopack and the fonts.

`task licenses` rebuilds the notices into `target/licenses` with cargo-about. It fails when a dependency uses a license that `about.toml` does not accept, so a new license is reviewed before it ships. `task build-release` runs it and embeds the result through the `WODOO_NOTICES` variable; other builds embed a short placeholder, and the release check rejects a package without the real notices.
