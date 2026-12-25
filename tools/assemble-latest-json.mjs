import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { validateVersion } from './check-release-version.mjs';

export function windowsUpdates(version) {
  return [
    { arch: 'x64', platform: 'windows-x86_64' },
    { arch: 'arm64', platform: 'windows-aarch64' },
  ].map(({ arch, platform }) => {
    const file = `Afterglow_${version}_windows_${arch}-standard-setup.exe`;
    const url = `https://github.com/niancapy/afterglow/releases/download/v${version}/${file}`;
    return { arch, platform, file, url };
  });
}

export function validatePubDate(value) {
  // The updater requires RFC 3339. Date.parse alone accepts local time and rolls invalid days forward.
  const match = typeof value === 'string' &&
    /^(\d{4}-\d{2}-\d{2})T(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})$/i.exec(value);
  if (!match || Number.isNaN(Date.parse(value)) || new Date(match[1]).toISOString().slice(0, 10) !== match[1]) {
    throw new Error('Invalid --pub-date: ' + value);
  }
}

function assemble({ dir, version, out, notes = '', 'pub-date': pubDate = new Date().toISOString(), 'require-platforms': required }) {
  if (!dir || !version || !out) throw new Error('Required arguments: --dir <dir> --version <X.Y.Z> --out <latest.json>');
  validateVersion(version);
  validatePubDate(pubDate);
  const files = new Set(readdirSync(dir));
  const platforms = {};
  for (const { platform, file, url } of windowsUpdates(version)) {
    if (!files.has(file) && !files.has(file + '.sig')) continue;
    const stat = statSync(join(dir, file));
    if (!stat.isFile() || !stat.size) throw new Error('Expected non-empty file: ' + file);
    const signature = readFileSync(join(dir, file + '.sig'), 'utf8').trim();
    if (!signature) throw new Error('Empty signature: ' + file + '.sig');
    platforms[platform] = { signature, url };
  }
  for (const name of required?.split(',') ?? []) {
    if (!Object.hasOwn(platforms, name.trim())) throw new Error('Missing required platform: ' + name);
  }
  if (!Object.keys(platforms).length) throw new Error('No signed standard installers for ' + version);
  const manifest = { version, notes, pub_date: pubDate, platforms };
  writeFileSync(out, JSON.stringify(manifest, null, 2) + '\n');
}

if (import.meta.main) {
  try {
    const { values } = parseArgs({ options: {
      dir: { type: 'string' },
      version: { type: 'string' },
      out: { type: 'string' },
      notes: { type: 'string' },
      'pub-date': { type: 'string' },
      'require-platforms': { type: 'string' },
    } });
    assemble(values);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
