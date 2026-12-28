# Doodoo slide-in case

A one-piece, open-top 3D-printed case for the [Doodoo rev 1.0.0 PCB](../odoo_display_rev_1.0.0/doodoo-hardware.kicad_pcb).
The board slides in from the back and clicks behind a latch.

**This design has not been test-printed yet.** Print the fit test and try it
with your board before you print the case.

| File | Use |
| --- | --- |
| `doodoo-fit-test.stl` | One groove and the latch, to check the fit |
| `doodoo-case.3mf` | The case, with wall and infill settings |
| `doodoo-case.stl` | The case, without settings |
| `doodoo-case.step` | The case, for editing in CAD software |
| `concepts.png`, `sleeve.png` | Early sketches; the final latch and sizes differ |

## Print

- PETG, 0.4 mm nozzle, 4 walls, 50% infill. The latch is more likely to snap in PLA.
- Flat on its bottom, no supports.
- 100% scale in millimeters. The case is about 65 × 94 × 14 mm.

## Fit

- Made for a 60 × 80 mm board, 1.6 mm thick ±10%.
- There is 8 mm free under the board, about 4 mm over the latch strip and the
  crossbar to its right, and 6.4 mm over the crossbar on the beacon cable side.

Tape the beacon cable to the underside of the board, then slide the board in
until it clicks. To remove it, lift the case, press the tab at the back down,
and slide the board out.
