#!/usr/bin/env node
// Builds out/hosted/_edit/page-map.json mapping each Corpus page_id to its
// repository-relative Markdown path under corpus/pages/.

import fs from "node:fs";
import path from "node:path";

const [pagesDir, outFile] = process.argv.slice(2);
if (!pagesDir || !outFile) {
  console.error("Usage: node deploy/build-page-map.mjs <pages-dir> <out-file>");
  process.exit(2);
}

const map = {};

function walk(dir) {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  entries.sort((a, b) => a.name.localeCompare(b.name));
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(full);
    } else if (entry.isFile() && entry.name.endsWith(".md")) {
      const id = entry.name.slice(0, -3);
      const rel = path.posix.join("corpus/pages", path.relative(pagesDir, full).split(path.sep).join("/"));
      map[id] = rel;
    }
  }
}

walk(pagesDir);
fs.mkdirSync(path.dirname(outFile), { recursive: true });
fs.writeFileSync(outFile, JSON.stringify(map, null, 2) + "\n", "utf8");
console.log(`page-map: ${Object.keys(map).length} pages written to ${outFile}`);
