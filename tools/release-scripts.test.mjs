import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { machine, tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { validateVersion } from './check-release-version.mjs';

const tools = import.meta.dirname;
const check = join(tools, 'check-release-version.mjs');
const assemble = join(tools, 'assemble-latest-json.mjs');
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

test('Android versionCode reserves three digits per minor and patch and stays in Tauri range', () => {
  for (const valid of ['0.0.1', '0.4.1', '2099.999.999', '2100.0.0']) validateVersion(valid);
  for (const invalid of ['0.0.0', '0.1000.0', '1.0.1000-rc.1', '2100.0.1', '2148.0.0']) {
    assert.throws(() => validateVersion(invalid), /Invalid Android versionCode/);
  }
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
  write('package.json', JSON.stringify({ version: '0.4.1000' }));
  run([script], /Invalid Android versionCode/);
});

const base64 = data => Buffer.from(data).toString('base64');

const standard = 'Afterglow_1.2.3-rc.1_windows_x64-standard-setup.exe';
const offline = 'Afterglow_1.2.3-rc.1_windows_x64-offline-setup.exe';
const arm = 'Afterglow_1.2.3-rc.1_windows_arm64-standard-setup.exe';
const armOffline = 'Afterglow_1.2.3-rc.1_windows_arm64-offline-setup.exe';
const sourceNames = {
  [standard]: 'Afterglow_1.2.3-rc.1_x64-setup.exe',
  [offline]: 'Afterglow_1.2.3-rc.1_x64-setup.exe',
  [arm]: 'Afterglow_1.2.3-rc.1_arm64-setup.exe',
};

function release(t, arch = 'all', signedVersion = version) {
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
  const installers = arch === 'arm64' ? [arm] : [standard, offline];
  if (arch === 'all') installers.push(arm);
  for (const file of installers) {
    const algorithm = file === offline ? 'Ed' : 'ED';
    const data = randomBytes(64);
    const signed = algorithm === 'ED' ? createHash('blake2b512').update(data).digest() : data;
    const sig = sign(null, signed, privateKey);
    const packet = Buffer.concat([Buffer.from(algorithm), id, sig]);
    const comment = 'timestamp:1234\tfile:' + sourceNames[file] + (algorithm === 'ED' ? '\tversion:' + signedVersion : '');
    const global = sign(null, Buffer.concat([sig, Buffer.from(comment)]), privateKey);
    const text = ['untrusted comment: test', base64(packet), 'trusted comment: ' + comment, base64(global), ''].join('\n');
    writeFileSync(join(dir, file), data);
    writeFileSync(join(dir, file + '.sig'), base64(text) + '\n');
  }
  const platforms = {};
  if (arch !== 'arm64') platforms['windows-x86_64'] = {
    url: 'https://github.com/niancapy/afterglow/releases/download/v1.2.3-rc.1/Afterglow_1.2.3-rc.1_windows_x64-standard-setup.exe',
    signature: readFileSync(join(dir, standard + '.sig'), 'utf8').trim(),
  };
  if (arch !== 'x64') platforms['windows-aarch64'] = {
    url: 'https://github.com/niancapy/afterglow/releases/download/v1.2.3-rc.1/Afterglow_1.2.3-rc.1_windows_arm64-standard-setup.exe',
    signature: readFileSync(join(dir, arm + '.sig'), 'utf8').trim(),
  };
  const manifest = { version, platforms };
  const latest = join(dir, 'latest.json');
  const verifyArgs = [verify, '--dir', dir, '--version', version, '--arch', arch, '--pubkey-file', config];
  function checkBundle(error) {
    writeFileSync(latest, JSON.stringify(manifest));
    run(verifyArgs, error);
  }
  const assembleArgs = [assemble, '--dir', dir, '--version', version, '--out', latest];
  return { dir, latest, assembleArgs, verifyArgs, checkBundle, writeKey, publicKey, manifest, platforms };
}

test('assemble pins both standard installers, strips signature whitespace and preserves release metadata', t => {
  const { latest, assembleArgs, verifyArgs, platforms } = release(t);
  const pub_date = '2026-12-25T10:00:00Z';
  run([...assembleArgs, '--require-platforms', 'windows-x86_64,windows-aarch64', '--notes', '多架构', '--pub-date', pub_date]);
  assert.deepEqual(JSON.parse(readFileSync(latest)), { version, notes: '多架构', pub_date, platforms });
  run(verifyArgs);
  run([...assembleArgs, '--pub-date', 'invalid'], /Invalid --pub-date/);
});

test('assemble requires complete signed pairs and all requested platforms', t => {
  const { dir, latest, assembleArgs, platforms } = release(t, 'x64');
  run(assembleArgs);
  assert.deepEqual(JSON.parse(readFileSync(latest)).platforms, platforms);
  run([...assembleArgs, '--require-platforms', 'windows-x86_64,windows-aarch64'], /Missing required platform: windows-aarch64/);
  const signature = join(dir, standard + '.sig');
  writeFileSync(signature, ' \r\n');
  run(assembleArgs, /Empty signature.*x64-standard/);
  rmSync(signature);
  run(assembleArgs, /ENOENT.*x64-standard-setup.exe.sig/);
  rmSync(join(dir, standard));
  run(assembleArgs, /No signed standard installers/);
});

test('assemble and verify reject dates the updater cannot parse', t => {
  const { assembleArgs, manifest, checkBundle } = release(t);
  manifest.pub_date = '2026-12-25T12:34:56.1234567+08:00';
  checkBundle();
  for (const date of ['2026-12-25', '2026-12-25T12:34:56', '2026-02-30T12:34:56Z']) {
    run([...assembleArgs, '--pub-date', date], /Invalid --pub-date/);
    manifest.pub_date = date;
    checkBundle(/Invalid --pub-date/);
  }
});

for (const arch of ['x64', 'arm64', 'all']) {
  test(`verify ${arch} checks exactly the required manifest platforms and authenticates every installer`, t => {
    const { dir, checkBundle, platforms } = release(t, arch);
    checkBundle();
    const files = arch === 'all' ? [standard, offline, arm] : arch === 'x64' ? [standard, offline] : [arm];
    for (const name of files) {
      const file = join(dir, name);
      const original = readFileSync(file);
      writeFileSync(file, 'tampered');
      checkBundle(/Invalid installer signature/);
      rmSync(file);
      checkBundle(/ENOENT/);
      writeFileSync(file, original);
    }
    if (arch === 'all') delete platforms['windows-aarch64'];
    else platforms.extra = {};
    checkBundle(/latest.json platforms/);
  });
}

test('reject ARM64 offline bundles and unsupported architectures', t => {
  const { dir, checkBundle, verifyArgs } = release(t, 'arm64');
  writeFileSync(join(dir, armOffline), 'invalid');
  checkBundle(/Unsupported ARM64 offline installer/);
  run([...verifyArgs, '--arch', 'x86'], /Expected --arch/);
});

test('reject swapped signatures even when the manifest matches the swapped files', t => {
  const { dir, platforms, checkBundle } = release(t);
  const x64 = platforms['windows-x86_64'];
  const arm64 = platforms['windows-aarch64'];
  [x64.signature, arm64.signature] = [arm64.signature, x64.signature];
  checkBundle(/latest.json signature mismatch/);
  writeFileSync(join(dir, standard + '.sig'), x64.signature);
  writeFileSync(join(dir, arm + '.sig'), arm64.signature);
  checkBundle(/Invalid installer signature/);
});

test('reject an intact x64 installer and signature staged as ARM64 before publication', t => {
  const { dir, assembleArgs, verifyArgs } = release(t);
  for (const suffix of ['', '.sig']) copyFileSync(join(dir, standard + suffix), join(dir, arm + suffix));
  run([...assembleArgs, '--require-platforms', 'windows-x86_64,windows-aarch64']);
  run(verifyArgs, /Signed filename mismatch.*arm64-standard/);
});

test('reject missing ARM64 signature while x64 remains complete', t => {
  const { dir, checkBundle } = release(t);
  checkBundle();
  rmSync(join(dir, arm + '.sig'));
  checkBundle(/ENOENT.*arm64-standard-setup.exe.sig/);
});

test('reject an installer signed for a different version even with a matching manifest', t => {
  release(t, 'all', '1.2.2').checkBundle(/Signed version mismatch/);
});

test('reject wrong public key, key ID or trusted comment', t => {
  const { dir, checkBundle, writeKey, publicKey } = release(t);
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
  const { manifest, platforms, checkBundle } = release(t);
  manifest.version = '1.2.3';
  checkBundle(/latest.json version/);
  manifest.version = version;
  for (const platform of Object.values(platforms)) {
    const { url, signature } = platform;
    platform.url = url.replace('download/v' + version, 'latest/download');
    checkBundle(/latest.json URL/);
    platform.url = url;
    platform.signature = 'mismatch';
    checkBundle(/latest.json signature/);
    platform.signature = signature;
  }
});

test('reject missing or empty release files', t => {
  const { dir, checkBundle } = release(t);
  const file = join(dir, offline + '.sig');
  writeFileSync(file, '');
  checkBundle(/non-empty file/);
  rmSync(file);
  checkBundle(/ENOENT/);
});

function installer(t) {
  const root = temporaryDir(t);
  const desktop = join(root, 'apps/desktop');
  const script = join(root, 'tools/build-installer.ps1');
  mkdirSync(join(root, 'tools'));
  copyFileSync(join(tools, 'build-installer.ps1'), script);
  mkdirSync(join(desktop, 'src-tauri'), { recursive: true });
  writeFileSync(join(desktop, 'src-tauri/tauri.conf.json'), JSON.stringify({ productName: 'Afterglow', version }));
  const cli = join(desktop, 'node_modules/@tauri-apps/cli');
  mkdirSync(cli, { recursive: true });
  writeFileSync(join(cli, 'tauri.js'), `
    const env = process.env;
    require('node:fs').writeFileSync('invocation.json', JSON.stringify({
      args: process.argv.slice(2),
      cflags: env.CFLAGS,
      rustflags: env.CARGO_ENCODED_RUSTFLAGS,
      androidFlags: env.CFLAGS_aarch64_linux_android,
      usesPath: env.TAURI_SIGNING_PRIVATE_KEY === 'test-key-path',
      usesInlineKey: env.TAURI_SIGNING_PRIVATE_KEY === 'inline-test-key',
    }));
  `);
  function build(args, env = {}, error) {
    const result = spawnSync('pwsh', ['-NoProfile', '-File', script, ...args], {
      encoding: 'utf8',
      env: {
        ...process.env,
        CFLAGS: '-DTEST',
        TAURI_SIGNING_PRIVATE_KEY: '',
        TAURI_SIGNING_PRIVATE_KEY_PATH: 'test-key-path',
        ...env,
      },
    });
    if (result.error) throw result.error;
    assert.equal(result.status, error ? 1 : 0, result.stderr || result.stdout);
    if (error) return assert.match(result.stderr, error);
    return JSON.parse(readFileSync(join(desktop, 'invocation.json')));
  }
  function stage(arch, target = '') {
    const dir = join(desktop, 'src-tauri/target', target, 'release/bundle/nsis');
    mkdirSync(dir, { recursive: true });
    const source = join(dir, `Afterglow_1.2.3-rc.1_${arch}-setup.exe`);
    writeFileSync(source, 'installer');
    writeFileSync(source + '.sig', ' signature\r\n');
    return dir;
  }
  return { root, build, stage };
}

test('native ARM64 builds omit MSVC flags and reject offline before signing', t => {
  const { build, stage } = installer(t);
  const env = { PROCESSOR_ARCHITECTURE: 'ARM64' };
  const dir = stage('arm64');
  const invocation = build([], env);
  assert.deepEqual(invocation.args, ['build', '--bundles', 'nsis']);
  assert.equal(invocation.cflags, '-DTEST');
  assert.equal(invocation.usesPath, true);
  assert.equal(readFileSync(join(dir, arm), 'utf8'), 'installer');
  assert.equal(readFileSync(join(dir, arm + '.sig'), 'utf8'), ' signature\r\n');
  assert.deepEqual(JSON.parse(readFileSync(join(dir, 'latest.json'))).platforms, {
    'windows-aarch64': {
      signature: 'signature',
      url: 'https://github.com/niancapy/afterglow/releases/download/v1.2.3-rc.1/Afterglow_1.2.3-rc.1_windows_arm64-standard-setup.exe',
    },
  });
  build(['-Arch', 'arm64', '-Offline'], { TAURI_SIGNING_PRIVATE_KEY_PATH: '' }, /tauri-bundler 2\.12\.6.*x86 WebView2/s);
  build(['-Offline'], env, /tauri-bundler 2\.12\.6/);
});

test('x64 builds preserve both variants and the pinned standard manifest when crossing from ARM64', t => {
  const { build, stage } = installer(t);
  const env = { PROCESSOR_ARCHITECTURE: 'ARM64', TAURI_SIGNING_PRIVATE_KEY: 'inline-test-key' };
  const dir = stage('x64', 'x86_64-pc-windows-msvc');
  const invocation = build(['-Arch', 'x64'], env);
  assert.deepEqual(invocation.args, ['build', '--bundles', 'nsis', '--target', 'x86_64-pc-windows-msvc']);
  assert.match(invocation.cflags, /^-DTEST "\/d1trimfile:/);
  assert.equal(invocation.usesInlineKey, true);
  stage('x64', 'x86_64-pc-windows-msvc');
  const offlineBuild = build(['-Offline', '-Arch', 'x64'], env);
  assert.equal(JSON.parse(offlineBuild.args.at(-1)).bundle.windows.webviewInstallMode.type, 'offlineInstaller');
  for (const name of [standard, offline]) {
    assert.equal(readFileSync(join(dir, name), 'utf8'), 'installer');
    assert.equal(readFileSync(join(dir, name + '.sig'), 'utf8'), ' signature\r\n');
  }
  assert.deepEqual(JSON.parse(readFileSync(join(dir, 'latest.json'))).platforms, {
    'windows-x86_64': {
      signature: 'signature',
      url: 'https://github.com/niancapy/afterglow/releases/download/v1.2.3-rc.1/Afterglow_1.2.3-rc.1_windows_x64-standard-setup.exe',
    },
  });
});

test('native default and explicit Windows target use the corresponding Cargo directories', t => {
  const { build, stage } = installer(t);
  const nativeArm = ['arm64', 'aarch64'].includes(machine()) || process.env.PROCESSOR_ARCHITECTURE === 'ARM64';
  stage(nativeArm ? 'arm64' : 'x64');
  assert.deepEqual(build([]).args, ['build', '--bundles', 'nsis']);
  stage('arm64', nativeArm ? '' : 'aarch64-pc-windows-msvc');
  const requested = build(['-Arch', 'arm64']);
  assert.deepEqual(requested.args.slice(3), nativeArm ? [] : ['--target', 'aarch64-pc-windows-msvc']);
  assert.equal(requested.cflags, '-DTEST');
  stage('arm64', 'aarch64-pc-windows-msvc');
  const explicit = build(['--target', 'aarch64-pc-windows-msvc']);
  assert.deepEqual(explicit.args, ['build', '--bundles', 'nsis', '--target', 'aarch64-pc-windows-msvc']);
  assert.equal(explicit.cflags, '-DTEST');
  build(['-Arch', 'x64', '--target', 'aarch64-pc-windows-msvc'], {}, /-Arch and --target must match/);
});

test('Android forwards ABI and debug options and remaps the Linux home directory', t => {
  const { build, root } = installer(t);
  const env = { USERPROFILE: '', HOME: root };
  const base = ['android', 'build', '--apk'];
  const defaults = ['--target', 'aarch64', 'x86_64'];
  const invocation = build(['-Android'], env);
  assert.deepEqual(invocation.args, [...base, ...defaults]);
  assert.ok(invocation.rustflags.split('\x1f').includes('--remap-path-prefix=' + root + '=~'));
  assert.ok(invocation.androidFlags.includes('-ffile-prefix-map=' + root + '=~'));
  assert.deepEqual(build(['-Android', '--split-per-abi'], env).args, [...base, '--split-per-abi', ...defaults]);
  assert.deepEqual(build(['-Android', '--debug', '--target', 'aarch64'], env).args, [...base, '--debug', '--target', 'aarch64']);
});
