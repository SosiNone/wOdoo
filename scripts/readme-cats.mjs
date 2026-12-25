// Writes the README's animated cats (docs/images/cat-*.svg) from the firmware's OLED frames.
// Run it after the cat changes: node scripts/readme-cats.mjs
import fs from 'node:fs';

const read = name => fs.readFileSync(new URL(`../firmware/odoo_display/${name}`, import.meta.url), 'utf8');
const SIZE = 64, BYTES = SIZE * SIZE / 8;
const bytes = [...read('cat_frames.h').split('CAT_FRAMES[')[1].matchAll(/0x([0-9a-f]{2})/g)].map(match => parseInt(match[1], 16));
// The frame order comes from animation.h, so the README plays what the board plays.
const animation = read('animation.h');
const sequence = name => JSON.parse(`[${animation.match(new RegExp(`${name}\\[\\] = \\{([\\d, ]+)\\};`))[1]}]`);

function pixels(frame) {
  const lit = (x, y) => x < SIZE && bytes[frame * BYTES + (y * SIZE + x >> 3)] >> (7 - x % 8) & 1;
  let path = '';
  for (let y = 0; y < SIZE; y++) for (let x = 0; x < SIZE; x++) {
    if (!lit(x, y)) continue;
    const start = x;
    while (lit(x, y)) x++;
    path += `M${start} ${y}h${x - start}v1h-${x - start}z`;
  }
  return path;
}

const poses = [
  ['typing', 'typing', 0, 200, 'A pixel cat typing on a small keyboard'],
  ['thinking', 'thinking', 8, 400, 'A pixel cat with a thought bubble'],
  ['sleeping', 'resting', 4, 400, 'A pixel cat curled up asleep'],
];
for (const [name, order, first, interval, title] of poses) {
  const steps = sequence(order);
  const frames = [...new Set(steps)];
  const css = frames.map(frame => {
    const keys = steps.map((step, i) => `${+(i / steps.length * 100).toFixed(3)}%{opacity:${+(step === frame)}}`);
    return `@keyframes f${frame}{${keys.join('')}}.f${frame}{animation:f${frame} ${steps.length * interval}ms step-end infinite}`;
  }).join('\n');
  const art = frames.map((frame, i) => `<path class="f${frame}" opacity="${+!i}" d="${pixels(first + frame)}"/>`).join('\n');
  fs.writeFileSync(new URL(`../docs/images/cat-${name}.svg`, import.meta.url), `<svg xmlns="http://www.w3.org/2000/svg" width="288" height="160" viewBox="0 0 144 80" role="img">
<title>${title}</title>
<style>
${css}
@media (prefers-reduced-motion:reduce){path{animation:none}}
</style>
<rect x=".5" y=".5" width="143" height="79" rx="8" fill="#102035" stroke="#2d4364"/>
<rect x="8" y="8" width="128" height="64" rx="2" fill="#04070c"/>
<g transform="translate(40 8)" fill="#eaf3ff" shape-rendering="crispEdges">
${art}
</g>
</svg>
`);
}
