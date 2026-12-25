import { createHash } from 'node:crypto';
import { createReadStream, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { validateVersion } from './check-release-version.mjs';

function readChecksums(dir, files) {
  const sums = new Map();
  const text = readFileSync(join(dir, 'SHA256SUMS.txt'), 'utf8');
  for (const line of text.replace(/\r?\n$/, '').split(/\r?\n/)) {
    const match = /^([0-9a-f]{64})  ([\w.-]+)$/i.exec(line);
    if (!match) throw new Error('Invalid SHA256SUMS.txt line: ' + line);
    const [, hash, name] = match;
    if (!files.includes(name)) throw new Error('Unexpected SHA256SUMS.txt entry: ' + name);
    if (sums.has(name)) throw new Error('Duplicate SHA256SUMS.txt entry: ' + name);
    sums.set(name, hash.toLowerCase());
  }
  return sums;
}

async function verifyRelease(dir, version, arch) {
  validateVersion(version);
  if (!['x64', 'arm64', 'all'].includes(arch)) throw new Error('Invalid --arch: ' + arch);
  const entries = readdirSync(dir);
  const forbidden = entries.find(name => /(^latest\.json$|\.sig$|_windows_arm64-offline-setup\.exe$)/i.test(name));
  if (forbidden) throw new Error('Unexpected release file: ' + forbidden);

  const prefix = 'Afterglow_' + version;
  const files = [];
  if (arch !== 'arm64') {
    files.push(prefix + '_windows_x64-standard-setup.exe', prefix + '_windows_x64-offline-setup.exe');
  }
  if (arch !== 'x64') files.push(prefix + '_windows_arm64-standard-setup.exe');
  if (arch === 'all') {
    files.push(...entries.filter(name => name.startsWith(prefix + '_android_') && name.endsWith('.apk')));
  }

  const sums = arch === 'all' ? readChecksums(dir, files) : null;
  for (const name of files) {
    if (!entries.includes(name)) throw new Error('Missing release file: ' + name);
    if (sums && !sums.has(name)) throw new Error('Missing SHA256SUMS.txt entry: ' + name);
    const hash = sums && createHash('sha256');
    const stream = createReadStream(join(dir, name), sums ? {} : { end: 1 });
    let first = true;
    for await (const chunk of stream) {
      if (first && name.endsWith('.exe') && chunk.toString('latin1', 0, 2) !== 'MZ') {
        throw new Error('Invalid MZ header: ' + name);
      }
      first = false;
      hash?.update(chunk);
    }
    if (first) throw new Error('Empty release file: ' + name);
    if (hash && hash.digest('hex') !== sums.get(name)) throw new Error('SHA-256 mismatch: ' + name);
  }
}

try {
  const { values } = parseArgs({ options: {
    dir: { type: 'string' },
    version: { type: 'string' },
    arch: { type: 'string', default: 'x64' },
  } });
  if (!values.dir || !values.version) throw new Error('Required arguments: --dir <dir> --version <X.Y.Z>');
  await verifyRelease(values.dir, values.version, values.arch);
  console.log('Verified Windows release ' + values.version + ' (' + values.arch + ')');
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
