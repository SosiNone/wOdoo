<div align="center">

<img src="assets/icon/wodoo.svg" width="88" height="88" alt="">

# wOdoo

**Your Odoo workday at a glance.**<br>
See your hours, know when you can leave, and check in or out from your Windows desktop.

<a href="https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo.exe"><img src="docs/images/download.svg" height="52" alt="Download for Windows"></a>

Free and open source · Windows 11 (x64) · Odoo 19

[Install](#install) · [Connect](#connect-to-your-odoo) · [USB display](#doodoo-the-desk-cat) · [Questions](#questions) · [For developers](#for-developers)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dashboard-dark.png">
  <img src="docs/images/dashboard-light.png" width="560" alt="The wOdoo dashboard: checked in since 15:27, 06:24 of 08:30 hours worked, leave at 19:33, total overtime +12:30, and a Check out button">
</picture>

</div>

## What you get

- **Today's progress.** See whether you're checked in, how long you've worked, and how much of your daily target is left.
- **When you can leave.** The dashboard works out the time you'll reach your target.
- **Your overtime balance.** The total through yesterday, straight from Odoo.
- **Quick check-in and check-out.** Use the button or press **Ctrl+B**. wOdoo asks you to confirm before it changes anything in Odoo.
- **A reminder when you forget.** If you start working while checked out, wOdoo tells you in the status bar.
- **Light and dark themes.** wOdoo follows Windows, or keeps the one you pick.

You can look around first: until you connect, wOdoo runs a demo with made-up data.

## Install

Download **[wOdoo.exe](https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo.exe)** and run it from any folder. It's the whole app in one file, and you don't need administrator rights. It doesn't update itself, so download it again when you want a newer version.

> [!NOTE]
> Windows may say **Windows protected your PC**, because wOdoo isn't code-signed yet. Choose **More info**, then **Run anyway**.

**Want automatic updates?** Download **[wOdoo-Setup.exe](https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Setup.exe)** and run it instead. It adds Start menu and desktop shortcuts, starts wOdoo and keeps it up to date.

## Connect to your Odoo

1. Choose **Connect to work** and enter your company's Odoo address, such as `https://odoo.example.com`.
2. Choose **Sign in with Edge** and sign in the way you always do.
3. Check that your name and company are right. That's it.

Checking in and out works when your company allows web attendance in Odoo. The [user guide](docs/guide.md) explains every reading, setting and keyboard shortcut.

## Doodoo, the desk cat

Doodoo is an optional little USB display for your desk. A cat keeps you company while you work, and one button checks you in and out.

<div align="center">
<table>
  <tr>
    <td align="center"><img src="docs/images/cat-typing.svg" width="240" alt="The cat types on a small keyboard"><br><b>You type, it types</b></td>
    <td align="center"><img src="docs/images/cat-thinking.svg" width="240" alt="The cat sits with a thought bubble"><br><b>You pause, it thinks</b></td>
    <td align="center"><img src="docs/images/cat-sleeping.svg" width="240" alt="The cat is curled up asleep"><br><b>Disconnected, it naps</b></td>
  </tr>
</table>
</div>

- **Hold the button** to check in or out, then press again to confirm.
- **Tap it** and the cat reacts.
- **A status light** glows green while you're checked in and amber while you're checked out.
- **An optional warning light** turns on when you're working but forgot to check in.

You build Doodoo yourself: the board design and firmware are in this repository. Start with the [board guide](docs/odoo-display.md).

## Questions

<details>
<summary><b>Does wOdoo see my password?</b></summary>
<br>

You type it on your company's own sign-in page, in a separate Microsoft Edge window. wOdoo takes over the signed-in Odoo session from that window and keeps it in memory only. The Edge window has its own profile on your PC, which can remember your sign-in.

</details>

<details>
<summary><b>Does it track what I do on my PC?</b></summary>
<br>

It only checks whether there was recent keyboard or mouse input, so it can remind you to check in. These readings stay in memory on your PC and are never sent to Odoo. If you use a Doodoo display, the cat follows them too. To turn this off, open **Settings** or press **Alt+A**.

</details>

<details>
<summary><b>Why does my overtime say "Unavailable"?</b></summary>
<br>

Your company's Odoo may lack the Time Off integration, or your account may not be allowed to read the balance. Everything else keeps working.

</details>

<details>
<summary><b>How do updates work?</b></summary>
<br>

`wOdoo.exe` doesn't update itself, so download it again when you want a newer version. **Settings → About** shows the version you have.

If you used `wOdoo-Setup.exe`, wOdoo downloads new versions in the background and installs them the next time it starts. **Settings → About** can install a waiting update right away.

</details>

<details>
<summary><b>How do I uninstall it?</b></summary>
<br>

Delete `wOdoo.exe`. If you used `wOdoo-Setup.exe`, uninstall wOdoo in Windows **Settings → Apps → Installed apps** instead. Your settings stay in `%LOCALAPPDATA%\wOdoo` in case you reinstall. Delete that folder to remove them too.

</details>

Something else? [Open an issue](https://github.com/SosiNone/wOdoo/issues). Issues are public, so leave out your company's Odoo address and any attendance details.

---

## For developers

wOdoo is a native Windows app written in Rust with [GPUI](https://gpui.rs). It uses the web endpoints Odoo already has, so there is nothing to install on the server.

### Quick start

You need the Visual Studio C++ build tools, the Windows SDK, [rustup](https://rustup.rs) and [Task](https://taskfile.dev).

```powershell
git clone https://github.com/SosiNone/wOdoo.git
cd wOdoo
task run
```

It opens in Demo, so you don't need an Odoo server to start.

| Command | What it does |
| --- | --- |
| `task run` | Build and run the app |
| `task check` | Formatting, Clippy, tests and the dependency license check |
| `task build-release` | Build the optimized executable with the license notices |
| `task odoo-display-build` | Compile the Doodoo firmware |

`task check` and `task build-release` also need [cargo-about](docs/development.md#releasing).

### Find your way around

| Path | Contents |
| --- | --- |
| [`src/api.rs`](src/api.rs) | Odoo requests, attendance and the overtime balance |
| [`src/browser.rs`](src/browser.rs) | Sign-in through a dedicated Edge profile |
| [`src/desktop.rs`](src/desktop.rs), [`src/desktop/`](src/desktop) | The window: dashboard, settings, theme and updates |
| [`src/display.rs`](src/display.rs), [`src/display/`](src/display) | The USB display connection |
| [`firmware/`](firmware) | Doodoo firmware for the XIAO ESP32-C6, and the cat artwork |
| [`hardware/`](hardware/odoo_display_rev_1.0.0) | The KiCad board project |

### Read more

- [Development guide](docs/development.md): testing, staging servers, releases and the app icon
- [Board guide](docs/odoo-display.md): wiring, flashing and the USB protocol
- [Changelog](CHANGELOG.md)

---

## License and credits

wOdoo is released under the [MIT License](LICENSE). Its dependencies keep their own licenses. All are permissive except `serialport`, which is under MPL-2.0, and none is GPL or LGPL. **Settings → About** in the app opens the full notices. The board project includes [third-party KiCad assets](hardware/odoo_display_rev_1.0.0/NOTICE.md) under their own licenses, and the [development guide](docs/development.md#source-provenance) records where the code came from.

wOdoo is an independent project, not affiliated with or endorsed by Odoo S.A. Odoo is a trademark of Odoo S.A.
