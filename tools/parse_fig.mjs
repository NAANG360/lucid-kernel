#!/usr/bin/env node
import fs from "fs";
import zlib from "zlib";
import { execFileSync } from "child_process";
import { decodeBinarySchema, compileSchema } from "kiwi-schema";
import { decompress as zstdDecompress } from "fzstd";

const figPath = process.argv[2] || "design/cosmosOS.fig";
let buf = fs.readFileSync(figPath);

// If ZIP archive, extract canvas.fig
if (buf[0] === 0x50 && buf[1] === 0x4b) {
  execFileSync("unzip", ["-o", figPath, "canvas.fig", "-d", "/tmp/fig_extract"], { stdio: "inherit" });
  buf = fs.readFileSync("/tmp/fig_extract/canvas.fig");
}

const magic = buf.subarray(0, 8).toString("ascii");
if (!magic.startsWith("fig-")) {
  throw new Error(`Unexpected .fig header: ${magic}`);
}
const version = buf.readUInt32LE(8);
console.log(`Header: ${magic} v${version}, canvas size=${buf.length} bytes`);

function decompressChunk(raw) {
  // Check zstd magic: 28 B5 2F FD
  if (raw.length >= 4 && raw[0] === 0x28 && raw[1] === 0xb5 && raw[2] === 0x2f && raw[3] === 0xfd) {
    return Buffer.from(zstdDecompress(raw));
  }
  try {
    return zlib.inflateRawSync(raw);
  } catch {
    return zlib.inflateSync(raw);
  }
}

const chunks = [];
let off = 12;
while (off + 4 <= buf.length) {
  const len = buf.readUInt32LE(off);
  off += 4;
  if (off + len > buf.length) break;
  chunks.push(decompressChunk(buf.subarray(off, off + len)));
  off += len;
}
console.log(`Decoded ${chunks.length} chunks:`, chunks.map((c) => c.length));

const schema = decodeBinarySchema(chunks[0]);
const compiled = compileSchema(schema);
const msg = compiled.decodeMessage(chunks[1]);
const nodes = msg.nodeChanges || [];
console.log(`Total nodeChanges: ${nodes.length}`);

function guidKey(g) {
  return g ? `${g.sessionID}:${g.localID}` : "none";
}

const byId = new Map();
const childrenOf = new Map();
for (const n of nodes) {
  const id = guidKey(n.guid);
  byId.set(id, n);
  const pid = guidKey(n.parentIndex?.guid);
  if (!childrenOf.has(pid)) childrenOf.set(pid, []);
  childrenOf.get(pid).push(n);
}
for (const arr of childrenOf.values()) {
  arr.sort((a, b) => (a.parentIndex?.position || "").localeCompare(b.parentIndex?.position || ""));
}

function rgbaHex(c, op = 1) {
  if (!c) return null;
  const r = Math.round((c.r || 0) * 255).toString(16).padStart(2, "0").toUpperCase();
  const g = Math.round((c.g || 0) * 255).toString(16).padStart(2, "0").toUpperCase();
  const b = Math.round((c.b || 0) * 255).toString(16).padStart(2, "0").toUpperCase();
  const a = (c.a ?? 1) * (op ?? 1);
  return a < 0.99 ? `#${r}${g}${b}@${a.toFixed(2)}` : `#${r}${g}${b}`;
}

function extractFills(paints) {
  if (!Array.isArray(paints)) return [];
  const out = [];
  for (const p of paints) {
    if (p.visible === false) continue;
    if (p.type === "SOLID") {
      const h = rgbaHex(p.color, p.opacity ?? 1);
      if (h) out.push(h);
    } else if (p.type) {
      if (p.stops && p.stops.length) {
        const stops = p.stops.map((s) => rgbaHex(s.color, 1)).join("->");
        out.push(`${p.type}(${stops})`);
      } else {
        out.push(p.type);
      }
    }
  }
  return out;
}

function collectTexts(node, out = []) {
  if (node.visible === false) return out;
  if (node.type === "TEXT" && node.textData?.characters) {
    const t = node.textData.characters.replace(/\s+/g, " ").trim();
    if (t) out.push(t.slice(0, 60));
  }
  for (const ch of childrenOf.get(guidKey(node.guid)) || []) {
    collectTexts(ch, out);
  }
  return out;
}

function dumpTree(node, depth = 0, maxDepth = 4) {
  if (node.visible === false) return null;
  const x = Math.round(node.transform?.m02 ?? 0);
  const y = Math.round(node.transform?.m12 ?? 0);
  const w = Math.round(node.size?.x ?? 0);
  const h = Math.round(node.size?.y ?? 0);
  const entry = {
    id: guidKey(node.guid),
    type: node.type,
    name: node.name || "",
    box: [x, y, w, h],
  };
  const fills = extractFills(node.fillPaints);
  if (fills.length) entry.fills = fills;
  const strokes = extractFills(node.strokePaints);
  if (strokes.length) entry.strokes = strokes;
  if (node.cornerRadius) entry.r = Math.round(node.cornerRadius);
  if (node.fontSize) entry.fs = Math.round(node.fontSize);
  if (node.fontName?.style) entry.fw = node.fontName.style;
  if (node.textData?.characters) {
    entry.text = node.textData.characters.replace(/\n/g, "\\n").slice(0, 120);
  }
  if (depth < maxDepth) {
    const ch = (childrenOf.get(guidKey(node.guid)) || [])
      .map((c) => dumpTree(c, depth + 1, maxDepth))
      .filter(Boolean);
    if (ch.length) entry.children = ch.slice(0, 40);
  }
  return entry;
}

// Find CANVAS (pages)
const pages = nodes.filter((n) => n.type === "CANVAS");
const allFrames = [];
const mdLines = [
  "# cosmosOS Figma Cache (`design/cosmosOS.fig`)",
  "",
  `Parsed locally from Git LFS (\`${nodes.length}\` total nodes across \`${pages.length}\` pages).`,
  "",
];

const KEY_RE = /setting|calc|clock|timer|alarm|stopwatch|note|prism|browser|safari|web|store|app|package|install|media|music|player|file|photo|oobe|setup|welcome|wifi|boot|home|desktop|dock|control|lock|notif|macbook/i;
const detailedFrames = {};

for (const page of pages) {
  const pid = guidKey(page.guid);
  const kids = (childrenOf.get(pid) || []).filter((c) => c.type === "FRAME" || c.type === "SECTION" || c.type === "COMPONENT");
  mdLines.push(`## Page: ${page.name} (${kids.length} top-level frames)`);
  mdLines.push("");
  for (const fr of kids) {
    const id = guidKey(fr.guid);
    const w = Math.round(fr.size?.x ?? 0);
    const h = Math.round(fr.size?.y ?? 0);
    const fills = extractFills(fr.fillPaints);
    const texts = collectTexts(fr);
    const summary = { id, page: page.name, name: fr.name, w, h, r: Math.round(fr.cornerRadius || 0), fills, texts: texts.slice(0, 20) };
    allFrames.push(summary);
    const textPreview = texts.slice(0, 10).join(" | ");
    mdLines.push(`- **\`${id}\` ${fr.name}** (${w}×${h}, bg=${fills[0] || "none"}, r=${summary.r}) — ${textPreview}`);

    const joined = `${fr.name} ${texts.join(" ")}`;
    if (KEY_RE.test(joined)) {
      detailedFrames[id] = dumpTree(fr, 0, 5);
    }
  }
  mdLines.push("");
}

fs.writeFileSync("design/FIGMA_CACHE.md", mdLines.join("\n"));
fs.writeFileSync("design/FIGMA_FRAMES_SUMMARY.json", JSON.stringify({ total_nodes: nodes.length, frames: allFrames }, null, 2));
fs.writeFileSync("design/FIGMA_APP_DETAILS.json", JSON.stringify(detailedFrames, null, 2));
console.log(`Wrote design/FIGMA_CACHE.md (${mdLines.length} lines), FIGMA_FRAMES_SUMMARY.json (${allFrames.length} frames), FIGMA_APP_DETAILS.json (${Object.keys(detailedFrames).length} detailed frames).`);
