// Tap reactions for the Odoo display cat. Every step is computed here and compiled into
// tables, so the firmware only plays them back and the previews show the same pixels.
// Coordinates are OLED pixels; the 64×64 cat is drawn at x = 32.

// A step frame that keeps the pose's own animation running underneath the overlays.
export const BASE = 255;
export const POSES = ['working', 'thinking', 'sleeping']; // CatAnimation::Pose order

// '#' lights a pixel, 'o' clears it so a sprite can sit in front of the cat, '.' is transparent.
const ART = {
  heart: ['.##.##.', '#######', '#######', '.#####.', '..###..', '...#...'],
  heartSmall: ['##.##', '#####', '.###.', '..#..'],
  bang: ['##', '##', '##', '##', '##', '##', '..', '##', '##'],
  question: ['.###.', '#...#', '....#', '...#.', '..#..', '.....', '..#..'],
  z: ['####', '..#.', '.#..', '####'],
  // A white paw outlined in black, so it stays apart from the white head it pats.
  arm: ['...o#####o...'],
  paw: ['..o#######o..', '.o#########o.', 'o###########o', 'o###o###o###o', 'o###o###o###o', '.ooo.ooo.ooo.'],
  wings: ['##...##', '###.###', '.#####.', '###.###', '##...##'],
  wingsUp: ['...#...', '..###..', '..###..', '..###..', '...#...'],
  fish: ['..####...#', '.######.##', '#o########', '.######.##', '..####...#'],
  mouse: ['..##.....', '.####....', '#o#####.#', '.######.#', '..#..#...'],
  mouseStep: ['..##.....', '.####....', '#o#####.#', '.######.#', '.#....#..'],
  zero: ['.###.', '#...#', '#..##', '#.#.#', '##..#', '#...#', '.###.'],
  one: ['..#..', '.##..', '..#..', '..#..', '..#..', '..#..', '.###.'],
  ring1: ring(1), ring2: ring(2), ring5: ring(5), ring8: ring(8), ring11: ring(11),
  pop: pop(),
};
// Confetti flips pixels, so it shows on the black screen and on the white cat alike.
const INVERTED = { dot: ['#'], dash: ['##'], tick: ['#', '#'] };

// The midpoint circle, as Adafruit GFX draws it.
function ring(r) {
  const grid = Array.from({ length: 2 * r + 1 }, () => Array(2 * r + 1).fill('.'));
  const plot = (x, y) => { grid[r + y][r + x] = '#'; };
  let f = 1 - r, ddx = 1, ddy = -2 * r, x = 0, y = r;
  plot(0, r); plot(0, -r); plot(r, 0); plot(-r, 0);
  while (x < y) {
    if (f >= 0) { y--; ddy += 2; f += ddy; }
    x++; ddx += 2; f += ddx;
    for (const [a, b] of [[x, y], [-x, y], [x, -y], [-x, -y], [y, x], [-y, x], [y, -x], [-y, -x]]) plot(a, b);
  }
  return grid.map(row => row.join(''));
}

// Eight short rays where the dream bubble was.
function pop() {
  const grid = Array.from({ length: 29 }, () => Array(29).fill('.'));
  for (let i = 0; i < 8; i++) {
    const a = i * Math.PI / 4;
    for (const r of [12, 14]) grid[14 + Math.round(r * Math.sin(a))][14 + Math.round(r * Math.cos(a))] = '#';
  }
  return grid.map(row => row.join(''));
}

const POSE_LAYOUT = {
  working: {
    pat: { x: 61, touch: 15, split: 30 }, heart: { x: 92, y: 20 }, land: { x: 52, y: 4 },
    bang: { x: 89, y: 2, inBubble: false }, squint: 2, startled: 0, hop: [-3, -5, -3, 0, 1, 0, 0, 0],
  },
  // The thought bubble fills the upper right, so hearts rise on the left and the ! goes inside it.
  thinking: {
    pat: { x: 56, touch: 19, split: 34 }, heart: { x: 30, y: 24 }, land: { x: 46, y: 8 },
    bang: { x: 84, y: 3, inBubble: true }, squint: BASE, startled: 8, hop: [0, -1, -1, 0, 1, 0, 0, 0],
  },
};

const mark = (sprite, x, y) => ({ sprite, x, y });
const step = (frame, marks = [], { dx = 0, dy = 0, split = 0 } = {}) => ({ frame, dx, dy, split, marks });
const steps = (count, make) => Array.from({ length: count }, (_, i) => make(i));
const rising = (sprite, x, y, age) => (age >= 0 && y - 2 * age >= 0 ? [mark(sprite, x, y - 2 * age)] : []);

function boop() {
  return steps(10, s => step(s < 7 ? 2 : BASE, s ? rising('heart', 86, 16, s - 1) : [], { dy: [1, -2, -3, -2, -1][s] ?? 0 }));
}

// A paw pats the head twice; each touch squashes the head by a pixel.
function pat(pose) {
  const { pat: paw, heart, squint } = POSE_LAYOUT[pose];
  const t = paw.touch;
  const bottoms = [null, t - 9, t - 2, t - 4, t, t - 4, t, t - 4, t, t - 7, t - 13];
  return steps(18, s => {
    const bottom = bottoms[s] ?? null;
    const marks = [];
    if (bottom !== null) {
      for (let y = 0; y <= bottom - 6; y++) marks.push(mark('arm', paw.x, y));
      marks.push(mark('paw', paw.x, bottom - 5));
    }
    marks.push(...rising('heart', heart.x, heart.y, s - 9));
    return step(s >= 2 && s < 15 ? squint : BASE, marks, { split: bottom === t ? paw.split : 0 });
  });
}

// Double-speed typing; zeros and ones arc off the right of the keyboard, clear of the whiskers.
function frenzy() {
  return steps(32, k => {
    const marks = [];
    for (let i = 0; i < 9; i++) {
      const age = k - 3 * i;
      if (age >= 0 && age < 12) {
        // One shared drift keeps the glyphs nine pixels apart; only their arcs differ.
        marks.push(mark(i % 2 ? 'zero' : 'one', 90 + age * 3, Math.round(44 - age * (3 + i % 3) + age * age / 4)));
      }
    }
    return step(k < 26 ? [0, 1, 0, 3][k % 4] : 2, marks);
  });
}

// Flutters in from the left, rests on the left ear, then the cat startles and it flies off.
function butterfly(pose) {
  const { land, bang, squint, startled, hop } = POSE_LAYOUT[pose];
  return steps(30, s => {
    if (s < 14) {
      const x = Math.round(-7 + (land.x + 7) * s / 14);
      const y = land.y + Math.round(9 * Math.abs(Math.sin(s * 0.8)) * (1 - s / 14));
      return step(BASE, [mark(s % 2 ? 'wingsUp' : 'wings', x, y)]);
    }
    if (s < 22) return step(squint, [mark(Math.floor(s / 3) % 2 ? 'wingsUp' : 'wings', land.x, land.y)]);
    const k = s - 22, dy = hop[k];
    const marks = [mark(k % 2 ? 'wingsUp' : 'wings', land.x - (k + 1) * 6, land.y - (k + 1) * 2)];
    if (k < 6) marks.push(mark('bang', bang.x, bang.y + (bang.inBubble ? dy : 0)));
    return step(startled, marks, { dy });
  });
}

function idea() {
  return steps(12, s => {
    const dy = [1, -1, -1][s] ?? 0;
    return step(8, s >= 1 && s <= 10 ? [mark('bang', 84, 3 + dy)] : [], { dy });
  });
}

function heartBubble() {
  return steps(12, s => step(8, [s % 4 < 2 ? mark('heart', 82, 4) : mark('heartSmall', 83, 5)]));
}

function purr() {
  return steps(22, s => step(BASE, [[0, 30], [5, 16], [10, 34]].flatMap(([start, x]) => rising('heart', x, 24, s - start)),
    { dx: s < 18 ? s % 2 : 0 }));
}

function dream() {
  return steps(26, s => {
    const marks = [];
    if (s < 22) {
      if (s >= 1) marks.push(mark('ring1', 90, 22));
      if (s >= 2) marks.push(mark('ring2', 94, 15));
      if (s >= 3) {
        const r = s === 3 ? 5 : s === 4 ? 8 : 11;
        marks.push(mark(`ring${r}`, 110 - r, 13 - r));
      }
      if (s >= 5) marks.push(mark('fish', 105 + (s % 4 < 2 ? 0 : 1), 11));
    } else if (s < 24) {
      marks.push(mark('pop', 96, -1));
    }
    return step(4, marks);
  });
}

function sleepyEye() {
  return steps(18, s => (s < 10
    ? step(5, s >= 1 && s <= 8 ? [mark('question', 92, 8)] : [])
    : step(4, [mark('z', 91, 14 - 2 * (s - 10))])));
}

function mouse(pose) {
  return steps(36, k => {
    const marks = [mark(k % 2 ? 'mouseStep' : 'mouse', 126 - 4 * k, 59)];
    if (k >= 13 && k < 29) {
      if (pose === 'sleeping') return step(5, marks);
      const j = (k - 13) >> 1;
      if (j >= 1 && j <= 6) marks.push(mark('bang', 89, 2));
      return step(0, marks, { dy: [2, -5, -7, -6, -3, 0, 1, 0][j] });
    }
    if (pose === 'sleeping' && k >= 29) return step(4, [...marks, mark('z', 91, 14 - (k - 29))]);
    return step(BASE, marks);
  });
}

function confetti(pose) {
  const hop = pose === 'working' ? [1, -2, -3, -2, -1] : [1, -1, -1];
  return steps(40, k => {
    const marks = [];
    for (let i = 0; i < 28; i++) {
      const vx = ((i * 53) % 13 - 6) * 0.3, vy = -2.2 - ((i * 29) % 10) / 6;
      const x = Math.round(64 + ((i * 37) % 17 - 8) + vx * k), y = Math.round(16 + vy * k + 0.12 * k * k);
      marks.push(mark(['dot', 'dash', 'tick'][(i + k) % 3], x, y));
    }
    return step(pose === 'working' && k < 34 ? 2 : BASE, marks, { dy: hop[k >> 1] ?? 0 });
  });
}

// The firmware chooses among these by pose; see CatAnimation in animation.h.
export const REACTIONS = [
  { id: 'Boop', pose: 'working', tickMs: 100, steps: boop() },
  { id: 'PatWorking', pose: 'working', tickMs: 100, steps: pat('working') },
  { id: 'Frenzy', pose: 'working', tickMs: 50, steps: frenzy() },
  { id: 'ButterflyWorking', pose: 'working', tickMs: 100, steps: butterfly('working') },
  { id: 'MouseWorking', pose: 'working', tickMs: 50, steps: mouse('working') },
  { id: 'ConfettiWorking', pose: 'working', tickMs: 50, steps: confetti('working') },
  { id: 'Idea', pose: 'thinking', tickMs: 100, steps: idea() },
  { id: 'HeartBubble', pose: 'thinking', tickMs: 100, steps: heartBubble() },
  { id: 'Purr', pose: 'thinking', tickMs: 100, steps: purr() },
  { id: 'PatThinking', pose: 'thinking', tickMs: 100, steps: pat('thinking') },
  { id: 'ButterflyThinking', pose: 'thinking', tickMs: 100, steps: butterfly('thinking') },
  { id: 'ConfettiThinking', pose: 'thinking', tickMs: 50, steps: confetti('thinking') },
  { id: 'Dream', pose: 'sleeping', tickMs: 100, steps: dream() },
  { id: 'SleepyEye', pose: 'sleeping', tickMs: 100, steps: sleepyEye() },
  { id: 'MouseSleeping', pose: 'sleeping', tickMs: 50, steps: mouse('sleeping') },
];

// Packs each sprite as MSB-first rows: lit pixels, then the pixels it clears.
export function compileSprites() {
  const sprites = [];
  const bits = [];
  const pack = (rows, symbol) => {
    const width = rows[0].length, stride = Math.ceil(width / 8);
    if (!rows.join('').includes(symbol)) return null;
    const offset = bits.length;
    for (const row of rows) {
      const bytes = Array(stride).fill(0);
      for (let x = 0; x < width; x++) if (row[x] === symbol) bytes[x >> 3] |= 0x80 >> (x & 7);
      bits.push(...bytes);
    }
    return offset;
  };
  for (const [table, invert] of [[ART, false], [INVERTED, true]]) {
    for (const [name, rows] of Object.entries(table)) {
      if (rows.some(row => row.length !== rows[0].length)) throw new Error(`Sprite ${name} is not rectangular`);
      sprites.push({ name, rows, width: rows[0].length, height: rows.length, invert, ink: pack(rows, '#'), mask: pack(rows, 'o') });
    }
  }
  return { sprites, bits };
}

// Draws one reaction step into a 128×64 buffer of 0/255 values, the way the firmware does.
export function drawStep(pixels, step, baseFrame, catFrames, sprites) {
  const set = (x, y, value) => {
    if (x < 0 || x >= 128 || y < 0 || y >= 64) return;
    pixels[y * 128 + x] = value === 'invert' ? 255 - pixels[y * 128 + x] : value;
  };
  const frame = catFrames[step.frame === BASE ? baseFrame : step.frame];
  for (let y = 0; y < 64; y++) {
    const shift = y < step.split ? 1 : 0;
    for (let x = 0; x < 64; x++) if (frame[y * 64 + x]) set(32 + step.dx + x, step.dy + y + shift, 255);
  }
  for (const { sprite, x, y } of step.marks) {
    const art = sprites.find(entry => entry.name === sprite);
    art.rows.forEach((row, dy) => [...row].forEach((symbol, dx) => {
      if (symbol === 'o') set(x + dx, y + dy, 0);
    }));
    art.rows.forEach((row, dy) => [...row].forEach((symbol, dx) => {
      if (symbol === '#') set(x + dx, y + dy, art.invert ? 'invert' : 255);
    }));
  }
}

export function reactionHeader() {
  const { sprites, bits } = compileSprites();
  const index = new Map(sprites.map((sprite, i) => [sprite.name, i]));
  const marks = [];
  const stepRows = [];
  const reactionRows = [];
  for (const reaction of REACTIONS) {
    if (reaction.steps.length > 255 || reaction.tickMs > 255) throw new Error(`Reaction ${reaction.id} is too long`);
    reactionRows.push(`  {${POSES.indexOf(reaction.pose)}, ${reaction.tickMs}, ${stepRows.length}, ${reaction.steps.length}}, // ${reaction.id}`);
    for (const step of reaction.steps) {
      if (step.frame !== BASE && (step.frame < 0 || step.frame > 11)) throw new Error(`Reaction ${reaction.id} uses frame ${step.frame}`);
      // Marks entirely off screen are dropped, so every kept coordinate fits in an int8_t.
      const visible = step.marks.filter(({ sprite, x, y }) => {
        const art = sprites[index.get(sprite)];
        if (!art) throw new Error(`Reaction ${reaction.id} uses unknown sprite ${sprite}`);
        return x < 128 && y < 64 && x + art.width > 0 && y + art.height > 0;
      });
      if (visible.length > 255) throw new Error(`Reaction ${reaction.id} draws too many sprites`);
      stepRows.push(`{${step.frame}, ${step.dx}, ${step.dy}, ${step.split}, ${marks.length}, ${visible.length}}`);
      for (const { sprite, x, y } of visible) marks.push(`{${index.get(sprite)}, ${x}, ${y}}`);
    }
  }
  if (marks.length > 65535) throw new Error('Too many reaction sprites');
  const rows = (items, perLine) => {
    const lines = [];
    for (let i = 0; i < items.length; i += perLine) lines.push('  ' + items.slice(i, i + perLine).join(', ') + ',');
    return lines.join('\n');
  };
  const none = 0xffff;
  return `// Generated by task odoo-display-assets from scripts/odoo-cat-reactions.mjs.
#pragma once
#include <stdint.h>

enum CatReactionId : uint8_t {
${REACTIONS.map(reaction => `  CatReaction${reaction.id},`).join('\n')}
  CAT_REACTION_COUNT
};

// A step frame that keeps the pose's own animation running underneath the sprites.
static constexpr uint8_t CAT_BASE_FRAME = ${BASE};
static constexpr uint16_t CAT_NO_BITS = ${none};

// ink and mask index CAT_SPRITE_BITS (MSB-first rows); mask pixels are cleared before ink is drawn.
// Inverted sprites flip pixels instead of lighting them.
struct CatSprite { uint16_t ink, mask; uint8_t width, height; bool invert; };
struct CatMark { uint8_t sprite; int8_t x, y; };
// Rows above split are drawn one pixel lower, squashing the top of the cat.
struct CatStep { uint8_t frame; int8_t dx, dy; uint8_t split; uint16_t mark; uint8_t marks; };
// pose follows CatAnimation::Pose: 0 working, 1 thinking, 2 sleeping.
struct CatReaction { uint8_t pose, tickMs; uint16_t step; uint8_t steps; };

static constexpr uint8_t CAT_SPRITE_BITS[${bits.length}] = {
${rows(bits.map(byte => '0x' + byte.toString(16).padStart(2, '0')), 16)}
};

static constexpr CatSprite CAT_SPRITES[${sprites.length}] = {
${sprites.map(sprite => `  {${sprite.ink ?? none}, ${sprite.mask ?? none}, ${sprite.width}, ${sprite.height}, ${sprite.invert}}, // ${sprite.name}`).join('\n')}
};

static constexpr CatMark CAT_MARKS[${marks.length}] = {
${rows(marks, 8)}
};

static constexpr CatStep CAT_STEPS[${stepRows.length}] = {
${rows(stepRows, 4)}
};

static constexpr CatReaction CAT_REACTIONS[CAT_REACTION_COUNT] = {
${reactionRows.join('\n')}
};
`;
}
