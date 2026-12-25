# Using wOdoo

The [README](../README.md) covers installing and connecting. This guide has the details.

- [Install, update and uninstall](#install-update-and-uninstall)
- [Demo and Work](#demo-and-work)
- [The dashboard](#the-dashboard)
- [Connect to Work](#connect-to-work)
- [Total overtime](#total-overtime)
- [PC activity and reminders](#pc-activity-and-reminders)
- [Appearance and settings](#appearance-and-settings)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Doodoo USB display](#doodoo-usb-display)
- [What wOdoo stores](#what-wodoo-stores)

## Install, update and uninstall

[wOdoo-Setup.exe](https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Setup.exe) installs wOdoo for your Windows account in `%LOCALAPPDATA%\wOdooApp`, without administrator rights. It adds Start menu and desktop shortcuts and starts the app.

The installer is not code-signed yet, so Windows SmartScreen may say **Windows protected your PC**. Choose **More info**, then **Run anyway**. You see this only for the first download.

Installed copies update themselves. wOdoo checks GitHub Releases when it starts and every 6 hours, and downloads a new version in the background. The status bar then shows **Update X ready**, and the update installs the next time wOdoo starts. **Settings → About** shows the version and the update status, with **Check now** and **Restart to update**.

To uninstall, use Windows **Settings → Apps → Installed apps**. Your settings and the Edge sign-in profile in `%LOCALAPPDATA%\wOdoo` are kept for a reinstall. Delete that folder to remove them too.

### Portable version

To use wOdoo without installing it, download [wOdoo-Portable.exe](https://github.com/SosiNone/wOdoo/releases/latest/download/wOdoo-Portable.exe) and run it from any folder. It is the whole app in one file and keeps its settings in `%LOCALAPPDATA%\wOdoo`, like the installed app.

It doesn't update itself: **Settings → About → Latest version** opens the download page. SmartScreen may warn again for each new download.

## Demo and Work

wOdoo opens **Work** when you have a saved Odoo server. A fresh install opens **Demo** with fictional data. Choose **Connect to work** to set up your server. To try Demo again, choose **Settings → Demo mode → Open demo**. This keeps your saved server and lets you return to Work at any time.

## The dashboard

The dashboard shows completed hours and minutes alongside your daily target, 8:30 by default. Each mark on the dial represents one percentage point. Once you reach the target, the dial stays full and the percentage and extra time keep counting. Select the pencil beside the target to edit it, or open **Settings** with the gear in the title bar.

**Leave at** estimates when you'll reach your target if you stay checked in or check in now. Once you reach it, the estimate changes to **Now** while you're checked in or **Done** after you check out. If the reading is stale, refresh to get a new estimate.

## Connect to Work

1. Choose **Connect to work**, enter the root HTTPS URL of your Odoo server, and choose **Sign in with Edge**.
2. Complete your regular sign-in in the dedicated Edge window. Check the displayed employee and company.
3. Use **Check in**, **Check out**, or **Ctrl+B** when Odoo allows web attendance. Confirm the action in wOdoo.

If Odoo's response to a check-in or check-out is lost, refresh and verify the actual status before trying again.

## Total overtime

**Total overtime** shows signed remaining compensable overtime through yesterday, after Odoo's time-off deductions and reservations, using the employee's Odoo timezone. Some Odoo installations lack the Time Off integration or the required read permissions. In that case, the balance displays **Unavailable** or retains the last reading marked **Stale**.

## PC activity and reminders

The status bar shows PC activity in every mode, including while signed out. wOdoo checks the current Windows session once a second while the window is visible or the display is enabled. It shows **PC idle** after 10 seconds without input. A long read or call can show as idle. Activity readings stay in memory on this PC. Detection is on by default. Toggle it in **Settings** or press **Alt+A**. The preference is saved on this PC.

If Odoo allows web attendance and confirms you are checked out, recent PC input shows a check-in reminder in the status bar. The reminder clears after 30 idle seconds or 30 seconds without a valid reading. Use **Check in** when you are ready to start. Hover over a long status bar warning to read it in full.

## Appearance and settings

**Settings → Appearance** follows Windows by default. Choose **Light** or **Dark** to keep wOdoo in that theme. Appearance and PC activity changes save immediately on this PC. For a new daily target, choose **Save** or press **Enter** in the field.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| **Ctrl+B** | Ask to check in or out, where enabled |
| **Ctrl+R** | Refresh |
| **Ctrl+,** | Open settings |
| **Ctrl+D** | Connect or disconnect the USB display |
| **Alt+A** | Turn PC activity detection on or off |
| **Tab** / **Shift+Tab** | Move between controls |
| **Enter** / **Space** | Activate the focused button |
| **Escape** | Cancel, or close settings |

## Doodoo USB display

1. Plug in the Doodoo rev 1.0.0 board with a USB data cable. See the [board and firmware guide](odoo-display.md) for setup and flashing. The same board also works with wterm.
2. Use **Connect** in the main screen's **Odoo display** row or press **Ctrl+D**. wOdoo connects to the remembered board or the only eligible Espressif device and shows its status in the row. When a choice is needed, wOdoo opens **Settings → Odoo display**. Use that section to switch boards, see connection errors, or forget a board. wOdoo reconnects to the enabled board across restarts and COM port changes.
3. In Demo, Work, or Staging, hold the board's button for about 800 ms to ask to check in or out. Release it, then press again within two seconds to confirm. A short tap outside a prompt makes the cat react. Demo uses fictional attendance.
4. If the board asks for GPS consent, open wOdoo and choose **Continue without GPS** or **Cancel**. On older builds of the firmware, the OLED may say **Open Odoo in wterm**. Use the app connected to the board.

The cat follows one-second PC activity samples, even when wOdoo is minimized or signed out. If activity detection is off, the cat follows attendance status. The optional beacon turns on after five seconds of continuous PC use while checked out and clears at the first quiet sample. The onboard LED shows attendance and connection status. Locking Windows cancels the board prompt, clears the beacon, and turns the LED teal.

The board reports its firmware version over USB. **Settings → Odoo display** shows **old firmware** if the reported version is below the version this wOdoo build expects, or if the board stays silent for 12 seconds after the first frame. Run the flash command shown there from your wOdoo checkout.

One app can use the COM port at a time. Choose **Disconnect** in the display row or press **Ctrl+D**, then wait for the port to be released before using wterm, a serial monitor, or the flasher.

## What wOdoo stores

wOdoo stores the server URL and its settings (`preferences.json`) under `%LOCALAPPDATA%\wOdoo` with an `%APPDATA%` fallback. The display's enabled state and USB identity are in `odoo-display.json` beside them.

Its dedicated Edge profile stays in that directory and can remember sign-in according to your organization's browser policy. The HTTP client keeps the Odoo session in process memory. **Disconnect**, in Settings, clears the app session.
