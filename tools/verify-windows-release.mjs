import { createHash, createPublicKey, verify } from 'node:crypto';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { basename, join } from 'node:path';
import { parseArgs } from 'node:util';
import { validatePubDate, windowsUpdates } from './assemble-latest-json.mjs';
import { validateVersion } from './check-release-version.mjs';

function decode(text, label) {
  const data = Buffer.from(text, 'base64');
  if (data.toString('base64') !== text) throw new Error('Invalid base64 in ' + label);
  return data;
}

function minisignLines(text, count, label) {
  const lines = decode(text.trim(), label).toString('utf8').trimEnd().split(/\r?\n/);
  if (lines.length !== count || !lines[0].startsWith('untrusted comment: ')) {
    throw new Error('Invalid minisign format in ' + label);
  }
  return lines;
}

function readKey(configFile) {
  const config = JSON.parse(readFileSync(configFile, 'utf8'));
  const pubkey = config.plugins?.updater?.pubkey;
  if (!pubkey) throw new Error('Missing plugins.updater.pubkey in ' + configFile);
  const [, encoded] = minisignLines(pubkey, 2, 'updater.pubkey');
  const packet = decode(encoded, 'updater.pubkey');
  if (packet.length !== 42 || packet.toString('utf8', 0, 2) !== 'Ed') {
    throw new Error('Invalid minisign public key');
  }
  const key = createPublicKey({
    format: 'jwk',
    key: { kty: 'OKP', crv: 'Ed25519', x: packet.subarray(10).toString('base64url') },
  });
  return { key, id: packet.subarray(2, 10) };
}

function verifyInstaller(file, signature, { key, id }, version) {
  const [, encoded, trusted, global] = minisignLines(signature, 4, file + '.sig');
  const packet = decode(encoded, file + '.sig');
  const algorithm = packet.toString('utf8', 0, 2);
  const prefix = 'trusted comment: ';
  if (packet.length !== 74 || !['ED', 'Ed'].includes(algorithm) || !trusted.startsWith(prefix)) {
    throw new Error('Invalid minisign signature in ' + file + '.sig');
  }
  if (!packet.subarray(2, 10).equals(id)) throw new Error('Key ID mismatch for ' + file);
  const sig = packet.subarray(10);
  const message = Buffer.concat([sig, Buffer.from(trusted.slice(prefix.length))]);
  if (!verify(null, message, key, decode(global, file + '.sig'))) {
    throw new Error('Invalid trusted comment signature for ' + file);
  }
  const fields = trusted.split('\t');
  const signedVersion = fields.find(field => field.startsWith('version:'));
  if (signedVersion && signedVersion !== 'version:' + version) {
    throw new Error('Signed version mismatch for ' + file);
  }
  const data = readFileSync(file);
  const signed = algorithm === 'ED' ? createHash('blake2b512').update(data).digest() : data;
  if (!verify(null, signed, key, sig)) throw new Error('Invalid installer signature for ' + file);
  // Tauri signs the NSIS name before build-installer.ps1 renames the pair for publication.
  const name = basename(file);
  const source = name.replace(/_windows_(x64|arm64)-(standard|offline)-setup\.exe$/, '_$1-setup.exe');
  if (!fields.includes('file:' + source) && !fields.includes('file:' + name)) {
    throw new Error('Signed filename mismatch for ' + file);
  }
}

function verifyRelease(dir, version, arch, configFile) {
  validateVersion(version);
  const updates = windowsUpdates(version).filter(update => arch === 'all' || update.arch === arch);
  if (!updates.length) throw new Error('Expected --arch x64, arm64 or all');
  const forbidden = `Afterglow_${version}_windows_arm64-offline-setup.exe`;
  if (existsSync(join(dir, forbidden)) || existsSync(join(dir, forbidden + '.sig'))) {
    throw new Error('Unsupported ARM64 offline installer: ' + forbidden);
  }
  const installers = updates.map(update => update.file);
  if (arch !== 'arm64') installers.push(`Afterglow_${version}_windows_x64-offline-setup.exe`);
  for (const name of ['latest.json', ...installers.flatMap(file => [file, file + '.sig'])]) {
    const stat = statSync(join(dir, name));
    if (!stat.isFile() || !stat.size) throw new Error('Expected non-empty file: ' + name);
  }
  const read = name => readFileSync(join(dir, name), 'utf8').trim();
  const manifest = JSON.parse(read('latest.json'));
  if (manifest.version !== version) throw new Error('latest.json version must equal ' + version);
  if (manifest.pub_date != null) validatePubDate(manifest.pub_date);
  if (Object.keys(manifest.platforms ?? {}).length !== updates.length) {
    throw new Error('latest.json platforms must match --arch ' + arch);
  }
  const signatures = new Map(installers.map(file => [file, read(file + '.sig')]));
  for (const { platform, file, url } of updates) {
    const entry = manifest.platforms[platform];
    if (entry?.url !== url) throw new Error('latest.json URL must equal ' + url);
    if (entry.signature !== signatures.get(file)) throw new Error('latest.json signature mismatch for ' + platform);
  }
  const key = readKey(configFile);
  for (const [file, signature] of signatures) verifyInstaller(join(dir, file), signature, key, version);
}

try {
  const { values } = parseArgs({ options: {
    dir: { type: 'string' },
    version: { type: 'string' },
    arch: { type: 'string', default: 'x64' },
    'pubkey-file': { type: 'string', default: join(import.meta.dirname, '../apps/desktop/src-tauri/tauri.conf.json') },
  } });
  if (!values.dir || !values.version) throw new Error('Required arguments: --dir <nsis-bundle-dir> --version <X.Y.Z>');
  verifyRelease(values.dir, values.version, values.arch, values['pubkey-file']);
  console.log('Verified Windows release ' + values.version + ' (' + values.arch + ')');
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
