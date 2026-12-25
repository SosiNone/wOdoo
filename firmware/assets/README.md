# OLED cat artwork

`cat-source.png` is the approved sheet created with the built-in ImageGen tool
for this project. Four columns show animation frames; the top row is typing and
the bottom row is resting. No new artwork is generated when building firmware.

The generation prompt requested a pure white-on-black, 1-bit pixel-art cat with
triangular ears and a visible tail: typing with alternating front paws at a tiny
keyboard while working, curled up with gentle breathing/blinking while off duty.
The sheet uses four equal columns and two equal rows, a common baseline, no text,
borders, gradients or device mockup. This is the cat chosen in the design preview.

`cat-thinking.png` has four frames of the same cat with an animated thought
bubble for PC idle. The original sleeping row is used when the board is offline.

`task odoo-display-assets` compiles both sheets into twelve 64×64 MSB-first 1-bit
frames in `firmware/odoo_display/cat_frames.h`, and creates an animated layout
preview under `target/odoo-display-previews`. Install Node and make `sharp`
available to it. Set `WODOO_NODE_MODULES` to the directory containing an
existing copy of `sharp` if Node cannot find it from this checkout. Previews
read the installed Adafruit GFX classic font from the Arduino sketchbook
(`ARDUINO_DIRECTORIES_USER` override).

The tap reactions reuse those frames. `scripts/odoo-cat-reactions.mjs` draws
their small sprites (paw, butterfly, mouse, fish, hearts) as text art and plans
every step, and the same task compiles them into
`firmware/odoo_display/cat_reactions.h`, so the firmware only plays tables back.
It also renders `reactions.gif`, every reaction looping in its own panel, and
`reactions.png`, a sheet of sampled steps for spotting overlaps and clipping.

The generated headers are checked in so Arduino builds need no asset-generation
tools. `node scripts/odoo-cat-assets.mjs --check` verifies them against their
sources.
