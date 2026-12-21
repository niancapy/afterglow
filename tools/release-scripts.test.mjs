import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

const tools = import.meta.dirname;
const check = join(tools, 'check-release-version.mjs');
const verify = join(tools, 'verify-windows-release.mjs');
const version = '1.2.3-rc.1';

function temporaryDir(t) {
  const dir = mkdtempSync(join(tmpdir(), 'afterglow-release-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function run(args, error) {
  const result = spawnSync(process.execPath, args, { encoding: 'utf8' });
  if (result.error) throw result.error;
  assert.equal(result.status, error ? 1 : 0, result.stderr || result.stdout);
  if (error) assert.match(result.stderr, error);
  return result.stdout.trim();
}

test('repository release version and exact tag', () => {
  const pkg = JSON.parse(readFileSync(join(tools, '../apps/desktop/package.json')));
  assert.equal(run([check]), pkg.version);
  assert.deepEqual(JSON.parse(run([check, '--json', '--tag', 'v' + pkg.version])), { version: pkg.version });
  run([check, '--tag', pkg.version], /expected tag/);
  run([check, '--tag', 'v' + pkg.version + '-wrong'], /expected tag/);
});

test('release workflow matches the certificate digest in both Android Build Tools formats', () => {
  const workflow = readFileSync(join(tools, '../.github/workflows/release.yml'), 'utf8');
  const [, pattern] = workflow.match(/actual=\$\(awk '\/([^/]+)\/ \{print \$NF\}'/);
  const certificate = new RegExp(pattern);
  for (const signer of ['Signer #1', 'V3.0 Signer:']) {
    assert.match(signer + ' certificate SHA-256 digest: abc', certificate);
    assert.doesNotMatch(signer + ' public key SHA-256 digest: def', certificate);
    assert.doesNotMatch(signer + ' certificate SHA-1 digest: ghi', certificate);
  }
});

test('prerelease versions agree independently of afterglow-store', t => {
  const root = temporaryDir(t);
  const script = join(root, 'tools/check-release-version.mjs');
  const desktop = join(root, 'apps/desktop');
  mkdirSync(join(root, 'tools'));
  mkdirSync(join(desktop, 'src-tauri'), { recursive: true });
  copyFileSync(check, script);
  const write = (file, data) => writeFileSync(join(desktop, file), data);
  const files = {
    'package.json': JSON.stringify({ version }),
    'package-lock.json': JSON.stringify({ version, packages: { '': { version } } }),
    'src-tauri/tauri.conf.json': JSON.stringify({ version }),
    'src-tauri/Cargo.toml': `[package]\nname = "afterglow"\nversion = "${version}"\n[dependencies]\n`,
    'src-tauri/Cargo.lock': `[[package]]\nname = "afterglow-store"\nversion = "0.1.0"\n[[package]]\nname = "afterglow"\nversion = "${version}"\n`,
  };
  for (const [file, data] of Object.entries(files)) write(file, data);
  assert.equal(run([script, '--tag', 'v' + version]), version);
  for (const [file, data] of Object.entries(files)) {
    write(file, data.replace(version, '2.0.0'));
    run([script], /Version mismatch/);
    write(file, data);
  }
  write('package-lock.json', JSON.stringify({ version, packages: { '': { version: '2.0.0' } } }));
  run([script], /packages\[""\].version/);
  for (const invalid of ['01.2.3', '1.2.3-rc.01', '1.2.3-rc..1', '1.2.3-']) {
    write('package.json', JSON.stringify({ version: invalid }));
    run([script], /Invalid release version/);
  }
});

const base64 = data => Buffer.from(data).toString('base64');

function release(t, signedVersion = version) {
  const dir = temporaryDir(t);
  const config = join(dir, 'tauri.conf.json');
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const id = randomBytes(8);
  function writeKey(key, keyId = id) {
    const raw = Buffer.from(key.export({ format: 'jwk' }).x, 'base64url');
    const packet = Buffer.concat([Buffer.from('Ed'), keyId, raw]);
    const pubkey = base64('untrusted comment: test key\n' + base64(packet) + '\n');
    writeFileSync(config, JSON.stringify({ plugins: { updater: { pubkey } } }));
  }
  writeKey(publicKey);
  const standard = `Afterglow_${version}_x64-standard-setup.exe`;
  const offline = `Afterglow_${version}_x64-offline-setup.exe`;
  for (const [file, algorithm] of [[standard, 'ED'], [offline, 'Ed']]) {
    const data = randomBytes(64);
    const signed = algorithm === 'ED' ? createHash('blake2b512').update(data).digest() : data;
    const sig = sign(null, signed, privateKey);
    const packet = Buffer.concat([Buffer.from(algorithm), id, sig]);
    const comment = 'timestamp:1234\tfile:' + file + (algorithm === 'ED' ? '\tversion:' + signedVersion : '');
    const global = sign(null, Buffer.concat([sig, Buffer.from(comment)]), privateKey);
    const text = ['untrusted comment: test', base64(packet), 'trusted comment: ' + comment, base64(global), ''].join('\n');
    writeFileSync(join(dir, file), data);
    writeFileSync(join(dir, file + '.sig'), base64(text) + '\n');
  }
  const platform = {
    url: `https://github.com/niancapy/afterglow/releases/download/v${version}/${standard}`,
    signature: readFileSync(join(dir, standard + '.sig'), 'utf8').trim(),
  };
  const manifest = { version, platforms: { 'windows-x86_64': platform } };
  function checkBundle(error) {
    writeFileSync(join(dir, 'latest.json'), JSON.stringify(manifest));
    run([verify, '--dir', dir, '--version', version, '--pubkey-file', config], error);
  }
  return { dir, standard, offline, checkBundle, writeKey, publicKey, manifest, platform };
}

test('both ED and Ed installers must have valid signatures', t => {
  const { dir, standard, offline, checkBundle } = release(t);
  checkBundle();
  for (const name of [standard, offline]) {
    const file = join(dir, name);
    const original = readFileSync(file);
    writeFileSync(file, 'tampered');
    checkBundle(/Invalid installer signature/);
    writeFileSync(file, original);
  }
});

test('reject an installer signed for a different version even with a matching manifest', t => {
  release(t, '1.2.2').checkBundle(/Signed version mismatch/);
});

test('reject wrong public key, key ID or trusted comment', t => {
  const { dir, offline, checkBundle, writeKey, publicKey } = release(t);
  writeKey(generateKeyPairSync('ed25519').publicKey);
  checkBundle(/Invalid trusted comment signature/);
  writeKey(publicKey, randomBytes(8));
  checkBundle(/Key ID mismatch/);
  writeKey(publicKey);
  const file = join(dir, offline + '.sig');
  const text = Buffer.from(readFileSync(file, 'utf8'), 'base64').toString();
  writeFileSync(file, base64(text.replace('timestamp:1234', 'timestamp:5678')));
  checkBundle(/Invalid trusted comment signature/);
});

test('latest.json pins version, URL and standard signature', t => {
  const { manifest, platform, checkBundle } = release(t);
  manifest.version = '1.2.3';
  checkBundle(/latest.json version/);
  manifest.version = version;
  const url = platform.url;
  platform.url = url.replace('download/v' + version, 'latest/download');
  checkBundle(/latest.json URL/);
  platform.url = url;
  platform.signature = 'mismatch';
  checkBundle(/latest.json signature/);
});

test('reject missing or empty release files', t => {
  const { dir, offline, checkBundle } = release(t);
  const file = join(dir, offline + '.sig');
  writeFileSync(file, '');
  checkBundle(/non-empty file/);
  rmSync(file);
  checkBundle(/ENOENT/);
});

test('installer maps signing path, pins download and remaps the Linux home directory', () => {
  const script = readFileSync(join(tools, 'build-installer.ps1'), 'utf8');
  assert.match(script, /if \(-not \$env:TAURI_SIGNING_PRIVATE_KEY\) [\s\S]+\$env:TAURI_SIGNING_PRIVATE_KEY = \$env:TAURI_SIGNING_PRIVATE_KEY_PATH/);
  assert.ok(script.includes('/releases/download/v$version/$standardName'));
  assert.ok(script.includes('if ($env:USERPROFILE) { $env:USERPROFILE } else { $env:HOME }'));
  assert.ok(script.includes('--remap-path-prefix=$userDir=~'));
  assert.ok(script.includes('-ffile-prefix-map=$userDir=~'));
});
