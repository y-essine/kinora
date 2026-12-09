// The "runtime" of a built Kinora.app: which native build it is. An over-the-air JS update is made for
// exactly one runtime, and a phone only takes updates for its own.
//
// It is a hash of the linker's UUIDs (LC_UUID) of the app's executable and of every framework inside
// it, so any native change (Swift, the Rust core, a pod, Hermes) gives a new one with nothing to bump
// by hand. The app computes the same from its own files (modules/kinora/ios/Ota.swift, `runtime`):
// keep the two in step.
//
//   node scripts/ota/runtime.mjs [path/to/Kinora.app]
import { createHash } from 'node:crypto';
import { closeSync, existsSync, openSync, readdirSync, readSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const APP_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
export const BUILT_APP = join(APP_DIR, 'ios/build/Build/Products/Release-iphoneos/Kinora.app');

function read(fd, offset, count) {
  const buf = Buffer.alloc(count);
  return buf.subarray(0, readSync(fd, buf, 0, count, offset));
}

/** LC_UUID of a Mach-O file (thin 64-bit, or the arm64 slice of a fat one) as lowercase hex, or null. */
export function machUUID(path) {
  let fd;
  try {
    fd = openSync(path, 'r');
  } catch {
    return null;
  }
  try {
    let start = 0;
    let head = read(fd, 0, 4096);
    if (head.length >= 8 && head.readUInt32BE(0) === 0xcafebabe) {
      const count = Math.min(head.readUInt32BE(4), 16);
      let found = -1;
      for (let i = 0; i < count && found < 0; i++) if (head.readUInt32BE(8 + i * 20) === 0x0100000c) found = i;
      if (found < 0) return null;
      start = head.readUInt32BE(8 + found * 20 + 8);
      head = read(fd, start, 32);
    }
    if (head.length < 32 || head.readUInt32LE(0) !== 0xfeedfacf) return null;
    const commands = read(fd, start + 32, Math.min(head.readUInt32LE(20), 4 << 20));
    let at = 0;
    for (let i = 0; i < head.readUInt32LE(16); i++) {
      if (at + 8 > commands.length) return null;
      const size = commands.readUInt32LE(at + 4);
      if (size < 8 || at + size > commands.length) return null;
      if (commands.readUInt32LE(at) === 0x1b && size >= 24) return commands.subarray(at + 8, at + 24).toString('hex');
      at += size;
    }
    return null;
  } finally {
    closeSync(fd);
  }
}

/** The runtime of a built .app (16 hex characters), with the parts it was made from. */
export function runtimeOf(app = BUILT_APP) {
  const exe = basename(app).replace(/\.app$/, '');
  const own = machUUID(join(app, exe));
  if (!own) throw new Error(`no Mach-O executable at ${join(app, exe)} (build the app first)`);
  const parts = [`${exe}=${own}`];
  const frameworks = join(app, 'Frameworks');
  if (existsSync(frameworks)) {
    const names = readdirSync(frameworks).filter((n) => n.endsWith('.framework')).map((n) => n.slice(0, -'.framework'.length));
    // Plain code-unit order, as Swift sorts these ASCII names.
    for (const name of names.sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))) {
      const uuid = machUUID(join(frameworks, `${name}.framework`, name));
      if (uuid) parts.push(`${name}=${uuid}`);
    }
  }
  return { runtime: createHash('sha256').update(parts.join('\n')).digest('hex').slice(0, 16), parts };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const verbose = process.argv.includes('-v');
  const app = process.argv.slice(2).find((a) => !a.startsWith('-'));
  try {
    const { runtime, parts } = runtimeOf(app ? resolve(app) : BUILT_APP);
    console.log(runtime);
    if (verbose) console.error(parts.join('\n'));
  } catch (e) {
    console.error(String(e.message ?? e));
    process.exit(1);
  }
}
