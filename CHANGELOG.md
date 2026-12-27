# Changelog

Versions follow [Semantic Versioning](https://semver.org/). Each release lists the user-facing changes since the previous release. The create-release skill writes a dated `## X.Y.Z - YYYY-MM-DD` section for every release, and the release notes on GitHub come from it.

## 0.7.4 - 2026-12-27

- The window no longer looks cut off when you restore wOdoo after minimizing it.
- The single-file download is now called `wOdoo.exe` instead of `wOdoo-Portable.exe`, and it is the standard way to get wOdoo. `wOdoo-Setup.exe` is still there if you want automatic updates.

## 0.7.3 - 2026-12-14

- The dashboard stays in place while attendance refreshes, so you can keep using it without interruption.
- Connection and refresh warnings appear in the status bar.
- Demo mode is now available from Settings.
- The portable download is a single executable you can run without installing wOdoo.

## 0.7.1 - 2026-12-13

The first release of wOdoo, a Windows app for your Odoo 19 attendance.

- See at a glance whether you're checked in, since when, and how much of your daily target you've worked, on a dial. The target is 8:30 by default. Change it with the pencil beside it.
- **Leave at** shows when you'll reach your target. **Total overtime** shows your overtime balance through yesterday.
- Check in and out with the button or **Ctrl+B**. wOdoo asks you to confirm before it changes anything in Odoo.
- Sign in to your company's Odoo with your usual account, in a separate Microsoft Edge window.
- The status bar shows whether your PC is active or idle. If you start working while checked out, wOdoo reminds you to check in. You can turn this off in Settings.
- Works with the optional Doodoo USB display: check in and out with its button, and see your status on its light.
- Until you choose **Connect to work**, wOdoo runs a demo with made-up data.
- Follows the Windows light or dark theme, or keeps the one you pick in Settings.
- Installs with one click and keeps itself up to date. **Settings → About** shows your version and can install a waiting update right away.
