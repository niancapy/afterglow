import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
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
  const signedVersion = trusted.split('\t').find(field => field.startsWith('version:'));
  if (signedVersion && signedVersion !== 'version:' + version) {
    throw new Error('Signed version mismatch for ' + file);
  }
  const data = readFileSync(file);
  const signed = algorithm === 'ED' ? createHash('blake2b512').update(data).digest() : data;
  if (!verify(null, signed, key, sig)) throw new Error('Invalid installer signature for ' + file);
}

function verifyRelease(dir, version, configFile) {
  validateVersion(version);
  const standard = 'Afterglow_' + version + '_x64-standard-setup.exe';
  const offline = 'Afterglow_' + version + '_x64-offline-setup.exe';
  for (const name of [standard, standard + '.sig', offline, offline + '.sig', 'latest.json']) {
    const stat = statSync(join(dir, name));
    if (!stat.isFile() || !stat.size) throw new Error('Expected non-empty file: ' + name);
  }
  const read = name => readFileSync(join(dir, name), 'utf8').trim();
  const manifest = JSON.parse(read('latest.json'));
  const platform = manifest.platforms?.['windows-x86_64'];
  const url = 'https://github.com/niancapy/afterglow/releases/download/v' + version + '/' + standard;
  if (manifest.version !== version) throw new Error('latest.json version must equal ' + version);
  if (platform?.url !== url) throw new Error('latest.json URL must equal ' + url);
  const signature = read(standard + '.sig');
  if (platform.signature?.trim() !== signature) throw new Error('latest.json signature mismatch');
  const key = readKey(configFile);
  verifyInstaller(join(dir, standard), signature, key, version);
  verifyInstaller(join(dir, offline), read(offline + '.sig'), key, version);
}

try {
  const { values } = parseArgs({ options: {
    dir: { type: 'string' },
    version: { type: 'string' },
    'pubkey-file': { type: 'string', default: join(import.meta.dirname, '../apps/desktop/src-tauri/tauri.conf.json') },
  } });
  if (!values.dir || !values.version) throw new Error('Required arguments: --dir <nsis-bundle-dir> --version <X.Y.Z>');
  verifyRelease(values.dir, values.version, values['pubkey-file']);
  console.log('Verified Windows release ' + values.version);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
