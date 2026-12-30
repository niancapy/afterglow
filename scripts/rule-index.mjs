#!/usr/bin/env node
/**
 * Zero-dependency Node.js path & filename-suffix rule router (write / check / for).
 */
import fs from "node:fs";
import path from "node:path";

const DEFAULT_RULES_DIR = "docs/rules";

function parseFrontmatter(text) {
  const lines = text.split(/\r?\n/);
  if (!lines.length || lines[0].trim() !== "---") return {};
  let endIdx = -1;
  for (let i = 1; i < lines.length; i++) {
    if (lines[i].trim() === "---") {
      endIdx = i;
      break;
    }
  }
  if (endIdx === -1) return {};

  const meta = { paths: [] };
  let inPaths = false;
  for (const raw of lines.slice(1, endIdx)) {
    const line = raw.trimEnd();
    if (!line.trim() || line.trim().startsWith("#")) continue;
    const kv = line.match(/^([a-zA-Z0-9_-]+)\s*:(.*)$/);
    if (kv) {
      const key = kv[1].trim();
      const val = kv[2].trim().replace(/^["']|["']$/g, "");
      if (key === "paths") {
        inPaths = true;
        if (val.startsWith("[") && val.endsWith("]")) {
          const items = val
            .slice(1, -1)
            .split(",")
            .map((s) => s.trim().replace(/^["']|["']$/g, ""))
            .filter(Boolean);
          meta.paths.push(...items);
          inPaths = false;
        }
      } else {
        inPaths = false;
        meta[key] = val;
      }
    } else if (inPaths && line.trimStart().startsWith("- ")) {
      const item = line.trimStart().slice(2).trim().replace(/^["']|["']$/g, "");
      if (item) meta.paths.push(item);
    }
  }
  return meta;
}

function globToRegex(pattern) {
  const pat = pattern.replace(/\\/g, "/").replace(/^\.\//, "");
  let out = "^";
  for (let i = 0; i < pat.length; ) {
    const c = pat[i];
    if (c === "*") {
      if (pat[i + 1] === "*") {
        if (pat[i + 2] === "/") {
          out += "(?:.*/)?";
          i += 3;
        } else {
          out += ".*";
          i += 2;
        }
      } else {
        out += "[^/]*";
        i += 1;
      }
    } else if (c === "?") {
      out += "[^/]";
      i += 1;
    } else {
      out += c.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      i += 1;
    }
  }
  out += "$";
  return new RegExp(out);
}

function matchPath(target, pattern) {
  const normTarget = target.replace(/\\/g, "/").replace(/^\.\//, "");
  const normPat = pattern.replace(/\\/g, "/").replace(/^\.\//, "");
  if (!normPat.includes("/")) {
    const base = normTarget.split("/").pop();
    if (globToRegex(normPat).test(base)) return true;
  }
  return globToRegex(normPat).test(normTarget);
}

function walkMarkdown(dir) {
  if (!fs.existsSync(dir)) return [];
  const res = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) res.push(...walkMarkdown(full));
    else if (entry.isFile() && entry.name.endsWith(".md")) res.push(full);
  }
  return res.sort();
}

function buildIndex(rulesDir, root) {
  const entries = [];
  for (const file of walkMarkdown(rulesDir)) {
    const rel = path.relative(root, file).replace(/\\/g, "/");
    const meta = parseFrontmatter(fs.readFileSync(file, "utf8"));
    if (!meta.paths || !meta.paths.length) continue;
    entries.push({
      file: rel,
      title: meta.title || path.basename(file, ".md"),
      paths: meta.paths,
    });
  }
  return entries;
}

function main() {
  const root = process.cwd();
  let args = process.argv.slice(2);
  let rulesDir = DEFAULT_RULES_DIR;
  if (args[0] === "--rules-dir" && args[1]) {
    rulesDir = args[1];
    args = args.slice(2);
  }
  const indexFile = path.join(rulesDir, "INDEX.json");
  const cmd = args[0];

  if (!cmd) {
    console.error("Usage: rule-index.mjs [--rules-dir DIR] <write|check|for> [paths...]");
    process.exit(2);
  }

  if (cmd === "write") {
    const entries = buildIndex(rulesDir, root);
    fs.mkdirSync(path.dirname(indexFile), { recursive: true });
    fs.writeFileSync(indexFile, JSON.stringify(entries, null, 2) + "\n", "utf8");
    console.log(`Wrote ${entries.length} rule entries to ${indexFile}`);
    return;
  }

  if (cmd === "check") {
    const expected = JSON.stringify(buildIndex(rulesDir, root), null, 2) + "\n";
    if (!fs.existsSync(indexFile)) {
      console.error(`Missing index file: ${indexFile}`);
      process.exit(1);
    }
    const actual = fs.readFileSync(indexFile, "utf8").replace(/\r\n/g, "\n");
    if (actual !== expected) {
      console.error(`Index out of date: ${indexFile}. Run \`rule-index.mjs write\`.`);
      process.exit(1);
    }
    console.log(`OK: ${indexFile} is up to date.`);
    return;
  }

  if (cmd === "for") {
    const targets = args.slice(1);
    if (!targets.length) {
      console.error("Usage: rule-index.mjs for <path> [<path> ...]");
      process.exit(2);
    }
    const entries = fs.existsSync(indexFile)
      ? JSON.parse(fs.readFileSync(indexFile, "utf8"))
      : buildIndex(rulesDir, root);
    const seen = new Set();
    const matched = [];
    for (const entry of entries) {
      if (targets.some((t) => entry.paths.some((p) => matchPath(t, p)))) {
        if (!seen.has(entry.file)) {
          seen.add(entry.file);
          matched.push(entry);
        }
      }
    }
    if (!matched.length) {
      console.log("No matching rules.");
      return;
    }
    for (const item of matched) {
      console.log(`- ${item.file} (${item.title})`);
    }
    return;
  }

  console.error(`Unknown command: ${cmd}`);
  process.exit(2);
}

main();
