import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

export function validateVersion(version) {
  const match = typeof version === 'string' &&
    /^(?:(?:0|[1-9]\d*)\.){2}(?:0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/.exec(version);
  if (!match || match[1]?.split('.').some(id => /^0\d+$/.test(id))) {
    throw new Error('Invalid release version: ' + version);
  }
  const [major, minor, patch] = version.split('-', 1)[0].split('.').map(Number);
  const versionCode = major * 1_000_000 + minor * 1_000 + patch;
  if (minor >= 1_000 || patch >= 1_000 || versionCode < 1 || versionCode > 2_100_000_000) {
    throw new Error('Invalid Android versionCode for ' + version + ': expected 1..2100000000 and minor/patch < 1000');
  }
}

function checkReleaseVersion(tag) {
  const desktop = join(import.meta.dirname, '../apps/desktop');
  const read = file => readFileSync(join(desktop, file), 'utf8');
  const { version } = JSON.parse(read('package.json'));
  validateVersion(version);
  const lock = JSON.parse(read('package-lock.json'));
  const manifest = read('src-tauri/Cargo.toml').split(/(?=^[ \t]*\[)/m)
    .find(section => /^\s*\[package\]/.test(section));
  const packages = read('src-tauri/Cargo.lock').split(/^\[\[package\]\]/m)
    .filter(section => /^name\s*=\s*"afterglow"\s*$/m.test(section));
  if (packages.length !== 1) throw new Error('Cargo.lock must contain exactly one afterglow package');
  const cargoVersion = section => section?.match(/^[ \t]*version\s*=\s*["']([^"']+)["']/m)?.[1];
  const versions = {
    'package-lock.json version': lock.version,
    'package-lock.json packages[""].version': lock.packages?.['']?.version,
    'tauri.conf.json version': JSON.parse(read('src-tauri/tauri.conf.json')).version,
    'Cargo.toml [package] version': cargoVersion(manifest),
    'Cargo.lock afterglow version': cargoVersion(packages[0]),
  };
  const errors = Object.entries(versions)
    .filter(([, value]) => value !== version)
    .map(([field, value]) => field + ' = ' + value);
  if (tag !== undefined && tag !== 'v' + version) errors.push('expected tag v' + version + ', got ' + tag);
  if (errors.length) throw new Error('Version mismatch with package.json ' + version + '\n' + errors.join('\n'));
  return version;
}

if (import.meta.main) {
  try {
    const { values } = parseArgs({ options: { tag: { type: 'string' }, json: { type: 'boolean' } } });
    const version = checkReleaseVersion(values.tag);
    console.log(values.json ? JSON.stringify({ version }) : version);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
