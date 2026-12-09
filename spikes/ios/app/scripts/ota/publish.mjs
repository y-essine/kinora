// kinora-publish: new JavaScript for the Kinora iOS app that is already on a phone, over the air.
//
// Bundles the app's JS the way the native build does (expo export:embed + hermesc, images next to the
// bundle), lists every file with its SHA-256 in a manifest, signs the manifest with the Ed25519 key in
// ~/.config/kinora/ota-key and uploads it to kinora-server (spikes/backend/src/ota.rs). The app checks
// the signature and every hash itself (modules/kinora/ios/Ota.swift) and uses it from its next launch.
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import { BUILT_APP, runtimeOf } from './runtime.mjs';

const APP_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const CONFIG = join(process.env.XDG_CONFIG_HOME || join(homedir(), '.config'), 'kinora');
const KEY_FILE = process.env.KINORA_OTA_KEY || join(CONFIG, 'ota-key');
/** scripts/ios-install.sh adds a line per install: runtime, variant, time, commit. */
const INSTALLS = join(CONFIG, 'ota-installs.tsv');
const KEY_SWIFT = join(APP_DIR, 'modules/kinora/ios/OtaKey.swift');
const BUNDLE = 'main.jsbundle';

const HELP = `kinora-publish: new JS for the installed Kinora iOS app, over the air

  kinora-publish [--note TEXT]        bundle the JS of this checkout, sign it, upload it
  kinora-publish --list               what the server has (newest first; * = what phones get)
  kinora-publish --rollback [ID]      publish again what an earlier update had (default: the one before
                                      the newest); "--rollback builtin" sends phones back to the JS in the app
  kinora-publish --runtime-id         the native build in ios/build, and the last one installed
  kinora-publish --init               make the signing key (once) and write its public half into the app

Options
  --runtime ID|built|installed   the native build to publish for. Default: the one last installed as
                                 Kinora (scripts/ios-install.sh records it); refuses when ios/build has
                                 moved on since, until you say which.
  --channel NAME                 default main (what release builds ask for)
  --base URL                     default $KINORA_API or https://kinora-api.yessine.xyz
  --dry-run                      bundle and sign, upload nothing (--out DIR keeps the files)
  --clean                        bundle with Metro's cache reset

A phone only takes an update made for its exact native build ("runtime", shown in Settings > About),
signed with this laptop's key (${KEY_FILE.replace(homedir(), '~')}), and newer than what it has.
A native change needs a new install over the cable; after it, publish again for the new build.`;

function fail(message) {
  console.error(`kinora-publish: ${message}`);
  process.exit(1);
}

function parse(argv) {
  const flags = {};
  const takes = new Set(['note', 'runtime', 'channel', 'base', 'out']);
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (!a.startsWith('--')) fail(`unexpected "${a}" (see --help)`);
    const name = a.slice(2);
    if (takes.has(name)) {
      if (argv[i + 1] === undefined) fail(`--${name} needs a value`);
      flags[name] = argv[++i];
    } else if (name === 'rollback') {
      flags.rollback = argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[++i] : true;
    } else if (['list', 'init', 'dry-run', 'clean', 'help', 'runtime-id'].includes(name)) {
      flags[name] = true;
    } else fail(`unknown option ${a} (see --help)`);
  }
  return flags;
}

// The key. Never printed; only its public half leaves this file.

function publicOf(key) {
  return createPublicKey(key).export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64');
}

function loadKey() {
  if (!existsSync(KEY_FILE)) fail(`no signing key at ${KEY_FILE}. Run: kinora-publish --init`);
  if (statSync(KEY_FILE).mode & 0o077) fail(`${KEY_FILE} is readable by others: chmod 600 it`);
  const key = createPrivateKey(readFileSync(KEY_FILE));
  if (key.asymmetricKeyType !== 'ed25519') fail(`${KEY_FILE} is not an Ed25519 key`);
  return key;
}

function keyInApp() {
  return existsSync(KEY_SWIFT) ? (/publicKey = "([^"]*)"/.exec(readFileSync(KEY_SWIFT, 'utf8'))?.[1] ?? null) : null;
}

function init() {
  if (!existsSync(KEY_FILE)) {
    mkdirSync(CONFIG, { recursive: true, mode: 0o700 });
    const { privateKey } = generateKeyPairSync('ed25519');
    writeFileSync(KEY_FILE, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
    chmodSync(KEY_FILE, 0o600);
    console.log(`Made the signing key: ${KEY_FILE} (keep a copy somewhere safe; it never goes in git)`);
  }
  const pub = publicOf(loadKey());
  if (keyInApp() !== pub) {
    writeFileSync(
      KEY_SWIFT,
      `/// The public half of the key app updates are signed with (Ed25519, base64). The private half stays on
/// the publisher's laptop (~/.config/kinora/ota-key). Written by \`scripts/kinora-publish --init\`; the
/// server needs the same value as KINORA_OTA_PUBKEY.
enum OtaKey {
  static let publicKey = "${pub}"
}
`,
    );
    console.log(`Wrote the public key into ${relative(process.cwd(), KEY_SWIFT)}: rebuild and reinstall the app.`);
  }
  console.log(`Public key: ${pub}\nThe server takes updates signed with it when KINORA_OTA_PUBKEY is set to that value.`);
}

// Which native build.

function installed() {
  if (!existsSync(INSTALLS)) return null;
  const lines = readFileSync(INSTALLS, 'utf8').split('\n').filter(Boolean).map((l) => l.split('\t'));
  const last = lines.filter((l) => l[1] === 'main').pop();
  return last ? { runtime: last[0], at: last[2], commit: last[3] } : null;
}

function built() {
  try {
    return runtimeOf(BUILT_APP).runtime;
  } catch {
    return null;
  }
}

function pickRuntime(flag) {
  const b = built();
  const i = installed();
  if (flag === 'built') return b ?? fail(`no build at ${BUILT_APP}`);
  if (flag === 'installed') return i?.runtime ?? fail(`no install recorded in ${INSTALLS}`);
  if (flag) return /^[A-Za-z0-9._-]{1,64}$/.test(flag) ? flag : fail('--runtime is an id like 3fa9c1d2e4b5a697, or built, or installed');
  if (i && b && i.runtime !== b) {
    fail(
      `the native build in ios/build (${b}) is not the one last installed as Kinora (${i.runtime}, ${i.at}).\n` +
        `  Phones with the installed one only take updates made for it: --runtime installed\n` +
        `  (only if this JS needs nothing native that was added since), or install the new build first.\n` +
        `  To publish for the build in ios/build anyway: --runtime built`,
    );
  }
  if (i) return i.runtime;
  if (b) {
    console.error(`No install recorded yet (${INSTALLS}): publishing for the build in ios/build (${b}).`);
    return b;
  }
  return fail('no native build found: build and install the app first, or pass --runtime ID (Settings > About shows its start)');
}

// The server.

async function api(base, path, init) {
  let res;
  try {
    res = await fetch(`${base}${path}`, init);
  } catch (e) {
    fail(`${base} can't be reached (${e.cause?.code ?? e.message})`);
  }
  const text = await res.text();
  let body = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    /* not JSON */
  }
  return { status: res.status, body, text };
}

const mb = (n) => (!n ? '-' : n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1e3))} kB`);
const when = (t) => new Date(t).toLocaleString('sv-SE').slice(0, 16);

async function list(base, channel, runtime) {
  const q = new URLSearchParams({ channel });
  if (runtime) q.set('runtime', runtime);
  const { status, body, text } = await api(base, `/v1/app/updates?${q}`);
  if (status !== 200) fail(`the server answered ${status}: ${text.slice(0, 200)}`);
  if (!body.length) return console.log(`No updates on ${base} for channel ${channel}${runtime ? `, runtime ${runtime}` : ''}.`);
  const offered = new Set();
  for (const u of body) {
    const mark = u.complete && !offered.has(u.runtime) ? '*' : ' ';
    if (u.complete) offered.add(u.runtime);
    console.log(`${mark} ${u.id.padEnd(26)} ${u.runtime}  ${when(u.created_at)}  ${mb(u.size).padStart(8)}  ${u.complete ? '' : '(incomplete) '}${u.note ?? ''}`);
  }
}

function signed(key, manifest) {
  const text = JSON.stringify(manifest);
  return { manifest: text, signature: sign(null, Buffer.from(text), key).toString('base64') };
}

function newId(created, hash) {
  const d = new Date(created).toISOString().replace(/[-:]/g, '');
  return `${d.slice(0, 8)}-${d.slice(9, 15)}-${hash.slice(0, 8)}`;
}

async function upload(base, payload, contents) {
  const { status, body, text } = await api(base, '/v1/app/updates', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(payload) });
  if (status === 403) fail(`the server refused the signature: ${body?.message ?? text}\n  Its KINORA_OTA_PUBKEY must be this laptop's public key (kinora-publish --init prints it).`);
  if (status !== 200) fail(`the server answered ${status}: ${body?.message ?? text.slice(0, 200)}`);
  let sent = 0;
  for (const sha of body.missing) {
    const bytes = contents?.get(sha);
    if (!bytes) fail(`the server lacks file ${sha} and it is not in this publish`);
    const gz = gzipSync(bytes, { level: 9 });
    const put = await api(base, `/v1/app/blobs/${sha}`, { method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: gz });
    if (put.status !== 200 && put.status !== 201) fail(`uploading ${sha} failed (${put.status}): ${put.body?.message ?? put.text.slice(0, 200)}`);
    sent += gz.length;
  }
  return { uploaded: body.missing.length, sent };
}

/** The newest update the server now offers must be ours, and its bundle must come back intact. */
async function confirm(base, channel, runtime, payload) {
  const { status, body } = await api(base, `/v1/app/update?${new URLSearchParams({ channel, runtime })}`);
  if (status !== 200 || body?.manifest !== payload.manifest) fail('uploaded, but the server does not offer it as the newest update (is a newer one published?). See --list.');
  const manifest = JSON.parse(payload.manifest);
  const bundle = manifest.files.find((f) => f.path === manifest.bundle);
  if (!bundle) return;
  const res = await fetch(`${base}/v1/app/blobs/${bundle.sha256}`);
  const got = createHash('sha256').update(Buffer.from(await res.arrayBuffer())).digest('hex');
  if (!res.ok || got !== bundle.sha256) fail('uploaded, but the bundle does not download intact from the server');
}

// The bundle.

function walk(dir, base = dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name), base) : [relative(base, join(dir, e.name))]));
}

/** Hermes bytecode's version (the VM in the app only runs its own). */
function hbcVersion(file) {
  const head = readFileSync(file).subarray(0, 12);
  return head.length === 12 && head.readBigUInt64LE(0) === 0x1f1903c103bc1fc6n ? head.readUInt32LE(8) : null;
}

function bundle(out, clean) {
  const require = createRequire(join(APP_DIR, 'package.json'));
  const cli = require.resolve('@expo/cli', { paths: [require.resolve('expo/package.json')] });
  const entry = execFileSync(process.execPath, ['-e', "require('expo/scripts/resolveAppEntry')", APP_DIR, 'ios', 'absolute'], { cwd: APP_DIR, encoding: 'utf8' }).trim().split('\n').pop();
  const os = { linux: 'linux64-bin', darwin: 'osx-bin', win32: 'win64-bin' }[process.platform];
  const hermesc = join(dirname(require.resolve('hermes-compiler/package.json')), 'hermesc', os, process.platform === 'win32' ? 'hermesc.exe' : 'hermesc');
  const work = mkdtempSync(join(tmpdir(), 'kinora-ota-'));
  try {
    const js = join(work, 'main.js');
    // The same commands as the native build (react-native-xcode.sh): Metro without minifying, then Hermes -O.
    const args = [cli, 'export:embed', '--entry-file', entry, '--platform', 'ios', '--dev', 'false', '--minify', 'false', '--bundle-output', js, '--assets-dest', out];
    if (clean) args.push('--reset-cache');
    const env = { ...process.env, NODE_ENV: 'production' };
    delete env.CI;
    let run = spawnSync(process.execPath, args, { cwd: APP_DIR, env, stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8' });
    if (run.status !== 0) fail(`bundling failed:\n${(run.stderr || run.stdout).trim().split('\n').slice(-25).join('\n')}`);
    run = spawnSync(hermesc, ['-emit-binary', '-max-diagnostic-width=80', '-O', '-out', join(out, BUNDLE), js], { stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8' });
    if (run.status !== 0) fail(`hermesc failed:\n${(run.stderr || '').trim().split('\n').slice(-15).join('\n')}`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  const version = hbcVersion(join(out, BUNDLE));
  if (version == null) fail('hermesc did not write Hermes bytecode');
  const embedded = join(BUILT_APP, BUNDLE);
  const theirs = existsSync(embedded) ? hbcVersion(embedded) : null;
  if (theirs != null && theirs !== version) fail(`this checkout's Hermes writes bytecode ${version}, the built app runs ${theirs}: install the new native build first`);
  return version;
}

async function main() {
  const flags = parse(process.argv.slice(2));
  if (flags.help) return console.log(HELP);
  if (flags.init) return init();
  const base = (flags.base || process.env.KINORA_API || 'https://kinora-api.yessine.xyz').replace(/\/+$/, '');
  const channel = flags.channel || 'main';

  if (flags['runtime-id']) {
    const i = installed();
    console.log(`ios/build:  ${built() ?? '(no build)'}`);
    console.log(`installed:  ${i ? `${i.runtime}  (${i.at}${i.commit ? `, ${i.commit}` : ''})` : '(none recorded)'}`);
    return;
  }
  if (flags.list) return list(base, channel, flags.runtime && !['built', 'installed'].includes(flags.runtime) ? flags.runtime : flags.runtime ? pickRuntime(flags.runtime) : null);

  const key = loadKey();
  const pub = publicOf(key);
  if (keyInApp() !== pub) fail(`the app is built with another public key than ${KEY_FILE}'s (modules/kinora/ios/OtaKey.swift): it would refuse this. See --init.`);
  const runtime = pickRuntime(flags.runtime);
  const created = Date.now();

  if (flags.rollback) {
    const { status, body, text } = await api(base, `/v1/app/updates?${new URLSearchParams({ channel, runtime, full: 'true' })}`);
    if (status !== 200) fail(`the server answered ${status}: ${text.slice(0, 200)}`);
    const done = body.filter((u) => u.complete);
    if (!done.length) fail(`nothing is published for runtime ${runtime} on channel ${channel}: nothing to roll back`);
    let files = [];
    let from = 'builtin';
    if (flags.rollback !== 'builtin') {
      const target = flags.rollback === true ? done[1] : done.find((u) => u.id === flags.rollback);
      if (flags.rollback !== true && !target) fail(`no update ${flags.rollback} for runtime ${runtime} (see --list)`);
      // Nothing before the newest: back to the JS built into the app.
      if (target) {
        const old = JSON.parse(target.manifest);
        if (old.files.length) {
          files = old.files;
          from = target.id;
        }
      }
    }
    const tag = createHash('sha256').update(JSON.stringify(files)).digest('hex');
    const manifest = { v: 1, id: newId(created, tag), channel, runtime, created, note: flags.note || (from === 'builtin' ? 'back to the built-in JS' : `rollback to ${from}`), ...(files.length ? { bundle: BUNDLE } : {}), files };
    const payload = signed(key, manifest);
    if (flags['dry-run']) return console.log(`Would publish ${manifest.id}: ${manifest.note} (runtime ${runtime}, replaces ${done[0].id})`);
    await upload(base, payload, null);
    await confirm(base, channel, runtime, payload);
    console.log(`Published ${manifest.id}: ${manifest.note}\n  runtime ${runtime}, channel ${channel}, replaces ${done[0].id}\n  Phones take it at their next check (on opening the app, then hourly) and use it from the launch after.`);
    return;
  }

  const out = flags.out ? resolve(flags.out) : mkdtempSync(join(tmpdir(), 'kinora-ota-out-'));
  try {
    if (flags.out) {
      rmSync(out, { recursive: true, force: true });
      mkdirSync(out, { recursive: true });
    }
    console.error('Bundling…');
    const hbc = bundle(out, flags.clean);
    const contents = new Map();
    const files = walk(out)
      .map((p) => p.split('\\').join('/'))
      .sort()
      .map((path) => {
        const bytes = readFileSync(join(out, path));
        const sha256 = createHash('sha256').update(bytes).digest('hex');
        contents.set(sha256, bytes);
        if (!/^[A-Za-z0-9._@+-]+(\/[A-Za-z0-9._@+-]+)*$/.test(path)) fail(`a file name the app would refuse: ${path} (letters, digits and . _ - @ + only)`);
        return { path, sha256, size: bytes.length };
      });
    const main = files.find((f) => f.path === BUNDLE);
    const manifest = { v: 1, id: newId(created, main.sha256), channel, runtime, created, ...(flags.note ? { note: flags.note } : {}), bundle: BUNDLE, files };
    const payload = signed(key, manifest);
    const total = files.reduce((n, f) => n + f.size, 0);
    if (flags.out) {
      writeFileSync(join(out, 'manifest.json'), payload.manifest);
      writeFileSync(join(out, 'manifest.sig'), payload.signature);
    }
    const summary = `  id       ${manifest.id}\n  runtime  ${runtime}   channel ${channel}\n  size     ${mb(total)} in ${files.length} files (bundle ${mb(main.size)}, Hermes bytecode ${hbc})`;
    if (flags['dry-run']) return console.log(`Signed, not uploaded (--dry-run)${flags.out ? `, in ${out}` : ''}:\n${summary}`);
    const { uploaded, sent } = await upload(base, payload, contents);
    await confirm(base, channel, runtime, payload);
    console.log(`Published to ${base}:\n${summary}\n  sent     ${uploaded} new file${uploaded === 1 ? '' : 's'}, ${mb(sent)} gzipped\n  Phones take it at their next check (on opening the app, then hourly) and use it from the launch after.`);
  } finally {
    if (!flags.out) rmSync(out, { recursive: true, force: true });
  }
}

main().catch((e) => fail(e?.stack ?? String(e)));
