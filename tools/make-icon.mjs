// Generates the app icon from code, so it can be tweaked and regenerated.
//
//   node tools/make-icon.mjs
//
// Writes:
//   assets/icon.ico        multi-size Windows icon (exe, installer)
//   assets/icon.png        256 px preview
//   assets/icon-64.rgba    raw 64x64 RGBA pixels for the window/taskbar icon
//
// Design: the in-app logo — a lime rounded square with a dark mouse cursor,
// plus three short "click" ticks at the tip on larger sizes.

import { writeFileSync, mkdirSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const LIME = [0x9b, 0xe1, 0x5d];
const DARK = [0x0b, 0x0d, 0x11];

// Shapes in a 0..1 unit square.
const MARGIN = 0.03;
const RADIUS = 0.23;
const CURSOR = [
  [0.33, 0.25],
  [0.77, 0.5],
  [0.56, 0.56],
  [0.5, 0.77],
];
const TIP = CURSOR[0];
const TICKS = [-90, -135, 180].map((deg) => {
  const a = (deg * Math.PI) / 180;
  const d = [Math.cos(a), Math.sin(a)];
  return [
    [TIP[0] + d[0] * 0.09, TIP[1] + d[1] * 0.09],
    [TIP[0] + d[0] * 0.17, TIP[1] + d[1] * 0.17],
  ];
});

function inRoundedSquare(x, y) {
  const lo = MARGIN + RADIUS;
  const hi = 1 - MARGIN - RADIUS;
  const cx = Math.min(Math.max(x, lo), hi);
  const cy = Math.min(Math.max(y, lo), hi);
  return (x - cx) ** 2 + (y - cy) ** 2 <= RADIUS ** 2 && x >= MARGIN && x <= 1 - MARGIN && y >= MARGIN && y <= 1 - MARGIN;
}

function inPolygon(x, y, pts) {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [xi, yi] = pts[i];
    const [xj, yj] = pts[j];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

function nearSegment(x, y, [a, b], halfWidth) {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  const t = Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy)));
  return (x - a[0] - t * dx) ** 2 + (y - a[1] - t * dy) ** 2 <= halfWidth ** 2;
}

/** RGBA pixels for one size, 4x4 supersampled. */
function render(size) {
  const ss = 4;
  const ticks = size >= 32;
  const tickHalf = Math.max(0.028, 0.9 / size);
  const px = new Uint8Array(size * size * 4);
  for (let py = 0; py < size; py++) {
    for (let pxl = 0; pxl < size; pxl++) {
      let bg = 0;
      let fg = 0;
      for (let sy = 0; sy < ss; sy++) {
        for (let sx = 0; sx < ss; sx++) {
          const x = (pxl + (sx + 0.5) / ss) / size;
          const y = (py + (sy + 0.5) / ss) / size;
          if (!inRoundedSquare(x, y)) continue;
          bg++;
          if (inPolygon(x, y, CURSOR) || (ticks && TICKS.some((s) => nearSegment(x, y, s, tickHalf)))) fg++;
        }
      }
      const n = ss * ss;
      const i = (py * size + pxl) * 4;
      const f = bg ? fg / bg : 0;
      for (let c = 0; c < 3; c++) px[i + c] = Math.round(LIME[c] * (1 - f) + DARK[c] * f);
      px[i + 3] = Math.round((bg / n) * 255);
    }
  }
  return px;
}

// ---- PNG encoding

const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td));
  return Buffer.concat([len, td, crc]);
}
function png(size, rgba) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  const raw = Buffer.alloc(size * (size * 4 + 1));
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0; // filter: none
    Buffer.from(rgba.buffer, y * size * 4, size * 4).copy(raw, y * (size * 4 + 1) + 1);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// ---- ICO (PNG-compressed entries, supported since Windows Vista)

function ico(images) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2); // icon
  header.writeUInt16LE(images.length, 4);
  const dir = Buffer.alloc(16 * images.length);
  let offset = 6 + dir.length;
  images.forEach(({ size, data }, i) => {
    const e = i * 16;
    dir[e] = size >= 256 ? 0 : size;
    dir[e + 1] = size >= 256 ? 0 : size;
    dir.writeUInt16LE(1, e + 4); // planes
    dir.writeUInt16LE(32, e + 6); // bits per pixel
    dir.writeUInt32LE(data.length, e + 8);
    dir.writeUInt32LE(offset, e + 12);
    offset += data.length;
  });
  return Buffer.concat([header, dir, ...images.map((im) => im.data)]);
}

const assets = join(ROOT, "assets");
mkdirSync(assets, { recursive: true });
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const images = sizes.map((size) => ({ size, data: png(size, render(size)) }));
writeFileSync(join(assets, "icon.ico"), ico(images));
writeFileSync(join(assets, "icon.png"), images.at(-1).data);
writeFileSync(join(assets, "icon-64.rgba"), render(64));
console.log(`wrote assets/icon.ico (${sizes.join(", ")} px), icon.png, icon-64.rgba`);
