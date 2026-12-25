# Doodoo Odoo display

The Doodoo rev 1.0.0 PCB uses a XIAO ESP32-C6 and a 128×64 SSD1306 OLED.
One USB-C data cable powers the board and connects it to wOdoo or wterm.

The cat follows the connected app's PC activity samples. It types when the
latest sample shows input in the past second and shows a thought bubble on the
first quiet sample. It sleeps when the board is offline. PC activity works
before Odoo is set up, too. With PC activity off, the cat types while checked
in and sleeps while checked out. Worked time appears in the app.

## Connect and use

1. Plug in the board and connect it in [wOdoo](../README.md#doodoo-usb-display)
   or [wterm](https://github.com/SosiNone/wterm/blob/main/docs/odoo-display.md).
2. Hold the board's button. A bar fills along the top edge of the OLED, and
   after **800 ms** it asks **Check in?** or **Check out?**. Release it.
3. Press the button again to confirm. The top bar drains over **2 seconds**,
   and the prompt cancels when it runs out. Either way the cat returns, and
   the LED turns green or amber once Odoo records the change.
4. If the OLED asks for GPS consent, respond in the app connected to the board.
   The OLED shows the result when Odoo responds.

A prompt confirms as soon as the press lands, however long you hold it.
Without a prompt, letting go before the bar fills is a tap: it never checks you
in or out, and the cat reacts instead (see [Tap the cat](#tap-the-cat)).
Disconnecting, expiry, or an attendance or account change cancels an
unconfirmed board prompt. Use wOdoo **Demo** or wterm **Mock** to try both
actions with sample data.

The warning light turns on once you have used the PC for 5 seconds without a
break while checked out. The host checks for input once a second, and the light
returns to Off at the first second without input or when you check in. **?**
marks stale time. **NO DATA** means the host has neither Odoo nor PC activity to
show. After 15 seconds without a valid frame, the board shows **OFFLINE** and
turns the light off.

The onboard RGB LED glows solid teal while Windows is locked. The button
cannot check in or out, and signing back in requires a fresh hold to open a
prompt. Flash the updated firmware to get the solid teal indication.
The LED breathes red while the board has no connection to an app and breathes
teal while there is no attendance data. Once Odoo is set up, it glows
green while you're checked in and amber while you're checked out.

One app can use the USB serial port at a time. Disconnect in the app that
has the board and wait for the port to be released before switching apps,
flashing, or opening Serial Monitor.

## Tap the cat

Tap the button and the cat reacts to what it's doing. Taps shuffle between
reactions and never play the same one twice in a row:

- Typing: a boop with a heart, a head pat, a typing frenzy, or a butterfly
  landing on an ear.
- Thinking: an idea or a heart in the thought bubble, purring, a head pat, or a
  butterfly.
- Sleeping: a dream about a fish, or one sleepy eye.

About one tap in 20 is rare instead: a mouse running past, or confetti.
The cat keeps its pose until the reaction ends, so lifting your hand from the
keyboard doesn't cut it short. Taps also work offline and while Windows is
locked, and they stay on the board. A prompt or message replaces a reaction
that is still playing.

## Board and firmware

Open the [rev 1.0.0 project](../hardware/odoo_display_rev_1.0.0/doodoo-hardware.kicad_pro)
in KiCad 10, or view the [schematic PDF](../hardware/odoo_display_rev_1.0.0/docs/doodoo-schematic.pdf).
See the [Seeed XIAO ESP32-C6 pinout](https://wiki.seeedstudio.com/xiao_esp32c6_getting_started/)
for the module's pin assignments.
The connectors and switch are through-hole parts fitted separately from
PCB assembly. Check the module labels before attaching them.

| Part | PCB connection |
| --- | --- |
| SSD1306 OLED | J1 pins 1–4 are GND, 3V3, SCL (D5 / GPIO23), SDA (D4 / GPIO22) |
| Kailh Choc switch | SW1 pulls D7 / GPIO17 low when pressed |
| AX510 beacon | J2 pins 1–3 are GND, USB VBUS, PWM (D6 / GPIO16 through U3) |
| Onboard RGB LED | D8 / GPIO19 through U1 (status light) |

Install Arduino CLI or Arduino IDE with the Espressif ESP32 core and
Adafruit SSD1306, GFX, and BusIO libraries. The build uses the existing
installation. It targets `esp32:esp32:XIAO_ESP32C6:CDCOnBoot=cdc` and writes
artifacts under `target/odoo-display`. In Arduino IDE, select **XIAO ESP32C6**
and enable **USB CDC On Boot**. The OLED probes `0x3C` then `0x3D`.

```powershell
task odoo-display-build
task odoo-display-flash PORT=COM4
```

Run these commands from the wOdoo checkout. Replace `COM4` with the connected
C6 port. Disconnect the display in wOdoo or wterm and close Serial Monitor
before flashing. If USB recovery is needed, hold BOOT, tap RESET, and release
BOOT, then upload using the bootloader's port.

wOdoo reads `FIRMWARE_VERSION` from [`version.h`](../firmware/odoo_display/version.h)
when it is built. Raise that number for firmware changes that require a reflash.
wterm supports v3 firmware version 1 or later. Either app shows **old firmware**
and the flash command when a board reports a version below the app's threshold
or does not report its version.

The alarm is the AX510 beacon on J2; the onboard RGB LED shows status. After
flashing, unplug and reconnect USB once to start the board and light together.
The AX510 starts lit, waits 1.5 seconds for the light to start, then steps
to Off in about 2 seconds. It switches to fast rotation when the alarm turns
on and cycles back to Off when it clears.
If the light loses sync after a board reset, unplug and reconnect USB.

## Verification

```powershell
task odoo-display-check
task odoo-display-build
task odoo-display-smoke PORT=COM4
```

The smoke script uses fictional frames. Disconnect the board in any connected
app first. Watch for the typing and thinking cats, check-in and checkout prompts,
the light turning on and off, and the sleeping cat under OFFLINE with the light off.
It prints the firmware version the board reports, and logs button replies if
you use the switch during the samples. Tap the
button while the typing, thinking, and sleeping cats show to see each pose's
reactions. Taps send no replies. To exercise the full button flow, connect
in wOdoo **Demo** or wterm **Mock**, let one prompt run out, and use a hold
and tap in both directions. Disconnect and repeat in the other app. Open a
prompt, press **Win+L**, and try the board button while locked. The prompt
should clear, the LED should stay solid teal, and attendance should stay the
same until you unlock Windows and complete a fresh hold and tap.

The sender and native firmware checks cover the serial parser, button
timing, beacon mode changes, animation, and tap reactions. The preview and artwork tasks
are documented [in the firmware assets guide](../firmware/assets/README.md).

## USB protocol v3

The link uses 115200 baud, 8N1, DTR asserted, and RTS deasserted. The
host sends a heartbeat every five seconds and sends changed readings
as soon as possible. All valid frames use tab separators and LF.

```text
WTERM_ODOO\t3\t0123456789abcdef\tlive\tok\tout\t255\t1\task-in\t42\tactive\n
WTERM_BTN\t3\t0123456789abcdef\tarm\n
WTERM_BTN\t3\t0123456789abcdef\tconfirm\t42\n
WTERM_BTN\t3\t0123456789abcdef\tcancel\t42\n
WTERM_FW\t3\t0123456789abcdef\t1\n
```

The host frame carries a fresh session token on each connection, source,
quality, attendance state, worked minutes, alarm flag, action phase,
prompt ID, and PC activity (`active` or `idle` from the latest one-second
sample, or `-` when activity is off or unavailable). The `locked` action
phase carries a zero prompt ID and disables the board button. The device
echoes the session token with each press and the prompt ID on confirmation and cancellation. The host also checks that the Odoo account
and attendance still match. The device answers every valid frame with its
firmware version and the session token. Boards from before that answer stay
silent, so the host treats a board that has not answered 12 seconds after the
first frame as old firmware. Frames carry no credentials or personal data.
