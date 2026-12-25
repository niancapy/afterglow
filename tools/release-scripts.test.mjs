import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { machine, tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { validateVersion } from './check-release-version.mjs';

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

const standard = 'Afterglow_1.2.3-rc.1_windows_x64-standard-setup.exe';
const offline = 'Afterglow_1.2.3-rc.1_windows_x64-offline-setup.exe';
const arm = 'Afterglow_1.2.3-rc.1_windows_arm64-standard-setup.exe';
const armOffline = 'Afterglow_1.2.3-rc.1_windows_arm64-offline-setup.exe';
const apk = 'Afterglow_1.2.3-rc.1_android_arm64.apk';
const checksums = [
  'e18eec4eaa67bf561f18a1a36eacf06a395839b73a3797598b7276f35d4c132a  ' + arm,
  'fd47ea4c6a62cded6b52256c01d6c5dd893c8d03ada2af150b84f74eef7a975b  ' + offline,
  'a7e6259e48f02435c45feb2c895c77c1cdb7550822f41ed3162e264076b1d4d8  ' + standard,
];
const apkSum = 'dd37c2d7274f7ea982cb83390c36918fee9ce8889073c44b68cdc00bdb8c3e04  ' + apk;

function release(t, arch) {
  const dir = temporaryDir(t);
  const write = (name, content) => writeFileSync(join(dir, name), content);
  if (arch !== 'arm64') {
    write(standard, 'MZstandard');
    write(offline, 'MZoffline');
  }
  if (arch !== 'x64') write(arm, 'MZarm64');
  if (arch === 'all') write('SHA256SUMS.txt', checksums.join('\n') + '\n');
  const verifyFiles = error => run([verify, '--dir', dir, '--version', version, '--arch', arch], error);
  return { dir, write, verifyFiles };
}

test('x64 requires two non-empty MZ installers and rejects legacy updater files', t => {
  const { dir, write, verifyFiles } = release(t, 'x64');
  assert.equal(verifyFiles(), 'Verified Windows release 1.2.3-rc.1 (x64)');
  for (const file of [standard + '.sig', 'latest.json']) {
    write(file, 'obsolete');
    verifyFiles(/Unexpected release file/);
    rmSync(join(dir, file));
  }
  write(standard, 'not an installer');
  verifyFiles(/Invalid MZ header: .*x64-standard/);
  write(standard, 'MZstandard');
  write(offline, '');
  verifyFiles(/Empty release file: .*x64-offline/);
  rmSync(join(dir, offline));
  verifyFiles(/Missing release file: .*x64-offline/);
});

test('arm64 requires only the standard installer and forbids offline bundles', t => {
  const { write, verifyFiles } = release(t, 'arm64');
  assert.equal(verifyFiles(), 'Verified Windows release 1.2.3-rc.1 (arm64)');
  write(arm, 'M');
  verifyFiles(/Invalid MZ header: .*arm64-standard/);
  write(arm, 'MZarm64');
  write(armOffline, 'MZoffline');
  verifyFiles(/Unexpected release file: .*arm64-offline/);
});

test('all recomputes every installer checksum and includes optional APKs', t => {
  const { write, verifyFiles } = release(t, 'all');
  assert.equal(verifyFiles(), 'Verified Windows release 1.2.3-rc.1 (all)');
  write(apk, 'apk');
  verifyFiles(/Missing SHA256SUMS.txt entry: .*android_arm64/);
  write('SHA256SUMS.txt', [apkSum, ...checksums].join('\r\n'));
  assert.equal(verifyFiles(), 'Verified Windows release 1.2.3-rc.1 (all)');
  for (const [file, content] of [[standard, 'MZstandard'], [offline, 'MZoffline'], [arm, 'MZarm64'], [apk, 'apk']]) {
    write(file, content.slice(0, -1) + '!');
    verifyFiles(/SHA-256 mismatch/);
    write(file, content);
  }
  write(arm, 'NZarm64');
  verifyFiles(/Invalid MZ header: .*arm64-standard/);
});

test('all requires exact, unique SHA256SUMS.txt entries with two spaces', t => {
  const { dir, write, verifyFiles } = release(t, 'all');
  rmSync(join(dir, 'SHA256SUMS.txt'));
  verifyFiles(/ENOENT.*SHA256SUMS.txt/);
  write('SHA256SUMS.txt', checksums.slice(1).join('\n'));
  verifyFiles(/Missing SHA256SUMS.txt entry: .*arm64-standard/);
  write('SHA256SUMS.txt', [...checksums, checksums[0]].join('\n'));
  verifyFiles(/Duplicate SHA256SUMS.txt entry/);
  write('SHA256SUMS.txt', [apkSum, ...checksums].join('\n'));
  verifyFiles(/Unexpected SHA256SUMS.txt entry/);
  for (const line of [
    checksums[0].slice(1), checksums[0].replace(/^./, 'g'), checksums[0].replace('  ', ' '),
    checksums[0].replace(/^e/, 'E'),
  ]) {
    write('SHA256SUMS.txt', [line, ...checksums.slice(1)].join('\n'));
    verifyFiles(/Invalid SHA256SUMS.txt line/);
  }
});

test('release verification rejects invalid architectures and out-of-range versions', t => {
  const dir = temporaryDir(t);
  run([verify, '--dir', dir, '--version', version, '--arch', 'x86'], /Invalid --arch/);
  run([verify, '--dir', dir, '--version', '2100.0.1', '--arch', 'all'], /Invalid Android versionCode/);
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
    }));
  `);
  function build(args, env = {}, error) {
    const result = spawnSync('pwsh', ['-NoProfile', '-File', script, ...args], {
      encoding: 'utf8',
      env: {
        ...process.env,
        CFLAGS: '-DTEST',
        TAURI_SIGNING_PRIVATE_KEY: '',
        TAURI_SIGNING_PRIVATE_KEY_PATH: '',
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
    return dir;
  }
  return { root, build, stage };
}

test('native ARM64 builds omit MSVC flags and reject offline packaging', t => {
  const { build, stage } = installer(t);
  const env = { PROCESSOR_ARCHITECTURE: 'ARM64' };
  const dir = stage('arm64');
  const invocation = build([], env);
  assert.deepEqual(invocation.args, ['build', '--bundles', 'nsis']);
  assert.equal(invocation.cflags, '-DTEST');
  assert.deepEqual(readdirSync(dir), [arm]);
  assert.equal(readFileSync(join(dir, arm), 'utf8'), 'installer');
  build(['-Arch', 'arm64', '-Offline'], {}, /tauri-bundler 2\.12\.6.*x86 WebView2/s);
  build(['-Offline'], env, /tauri-bundler 2\.12\.6/);
});

test('x64 builds preserve both variants without a signing key when crossing from ARM64', t => {
  const { build, stage } = installer(t);
  const env = { PROCESSOR_ARCHITECTURE: 'ARM64' };
  const dir = stage('x64', 'x86_64-pc-windows-msvc');
  const invocation = build(['-Arch', 'x64'], env);
  assert.deepEqual(invocation.args, ['build', '--bundles', 'nsis', '--target', 'x86_64-pc-windows-msvc']);
  assert.match(invocation.cflags, /^-DTEST "\/d1trimfile:/);
  stage('x64', 'x86_64-pc-windows-msvc');
  const offlineBuild = build(['-Offline', '-Arch', 'x64'], env);
  assert.equal(JSON.parse(offlineBuild.args.at(-1)).bundle.windows.webviewInstallMode.type, 'offlineInstaller');
  for (const name of [standard, offline]) {
    assert.equal(readFileSync(join(dir, name), 'utf8'), 'installer');
  }
  assert.deepEqual(readdirSync(dir).sort(), [offline, standard]);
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
