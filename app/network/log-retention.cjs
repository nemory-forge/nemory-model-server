'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {randomUUID} = require('node:crypto');
const {Writable} = require('node:stream');
const {spawn} = require('node:child_process');

const MiB = 1024 ** 2;
const day = 24 * 60 * 60 * 1000;
const defaults = {days: 30, limitMiB: 500};
const rotateBytes = 32 * MiB;
const logName = /^(?:https(?:-bootstrap)?|router(?:-bootstrap|-gpu-[1-9][0-9]*)?)-(?:out|error)\.log$/;
const archiveName = /^\d{8}-\d{6}-\d{3}-[0-9a-f]{8}$/;
const missing = error => error?.code === 'ENOENT';

function directory(location, create = false) {
  if (create) fs.mkdirSync(location, {recursive: true});
  try {
    if (!fs.lstatSync(location).isDirectory()) throw Error('Logpfad ist kein regulärer Ordner.');
    return fs.readdirSync(location, {withFileTypes: true});
  } catch (error) {
    if (missing(error)) return [];
    throw error;
  }
}

function files(location) {
  return directory(location).filter(entry => entry.isFile() && logName.test(entry.name)).flatMap(entry => {
    const file = path.join(location, entry.name);
    try {
      const stat = fs.lstatSync(file);
      return stat.isFile() ? [{file, bytes: stat.size, modified: stat.mtimeMs}] : [];
    } catch (error) {
      if (missing(error)) return [];
      throw error;
    }
  });
}

function archiveDirectories(logs) {
  const archive = path.join(logs, 'archive');
  return directory(archive).filter(entry => entry.isDirectory() && archiveName.test(entry.name))
    .map(entry => path.join(archive, entry.name));
}

function logFiles(root) {
  const logs = path.join(root, 'logs');
  const active = files(logs);
  const dirs = archiveDirectories(logs);
  return {active, dirs, archived: dirs.flatMap(files)};
}

function recentArchive(filename) {
  const name = path.basename(filename);
  if (!logName.test(name)) return undefined;
  for (const dir of archiveDirectories(path.dirname(filename)).sort().reverse()) {
    const candidate = path.join(dir, name);
    try { if (fs.lstatSync(candidate).isFile()) return candidate; }
    catch (error) { if (!missing(error)) throw error; }
  }
}

function validate(settings) {
  const {days, limitMiB} = settings;
  if (!Number.isInteger(days) || days < 1 || days > 365 ||
      !Number.isInteger(limitMiB) || limitMiB < 32 || limitMiB > 10240) {
    throw Error('Log-Aufbewahrung ist ungültig.');
  }
  return {days, limitMiB};
}

function settingsPath(root) { return path.join(root, 'config', 'log-retention.json'); }

function readPolicy(root) {
  try { return validate(JSON.parse(fs.readFileSync(settingsPath(root), 'utf8'))); }
  catch (error) {
    if (missing(error)) return defaults;
    throw error;
  }
}

function safePolicy(root) {
  try { return readPolicy(root); } catch { return defaults; }
}

function prune(root, policy, {all = false, now = Date.now()} = {}) {
  const {archived, dirs} = logFiles(root);
  archived.sort((a, b) => a.modified - b.modified || a.file.localeCompare(b.file));
  let bytes = archived.reduce((sum, item) => sum + item.bytes, 0);
  let retained = 0;
  for (const item of archived) {
    if (!all && now - item.modified <= policy.days * day && bytes <= policy.limitMiB * MiB) break;
    try { fs.unlinkSync(item.file); bytes -= item.bytes; }
    catch (error) {
      if (missing(error)) bytes -= item.bytes;
      else retained++;
    }
  }
  for (const dir of dirs) {
    // Another writer may be about to move a log into a newly created archive.
    try { if (now - fs.statSync(dir).birthtimeMs > 10000) fs.rmdirSync(dir); } catch {}
  }
  return retained;
}

function archive(root, entries, now = new Date()) {
  if (!entries.length) return;
  const archives = path.join(root, 'logs', 'archive');
  directory(archives, true);
  const pad = (value, length = 2) => String(value).padStart(length, '0');
  const date = pad(now.getFullYear(), 4) + pad(now.getMonth() + 1) + pad(now.getDate());
  const time = pad(now.getHours()) + pad(now.getMinutes()) + pad(now.getSeconds());
  const stamp = date + '-' + time + '-' + pad(now.getMilliseconds(), 3) + '-' + randomUUID().slice(0, 8);
  const target = path.join(archives, stamp);
  fs.mkdirSync(target);
  try {
    for (const {file} of entries) fs.renameSync(file, path.join(target, path.basename(file)));
  } finally {
    try { fs.rmdirSync(target); } catch {}
  }
}

function start(root) {
  const logs = path.join(root, 'logs');
  directory(logs, true);
  archive(root, files(logs));
  prune(root, safePolicy(root));
}

function createLogWriter(root, bytesPerFile = rotateBytes) {
  directory(path.join(root, 'logs'), true);
  const streams = [];
  let lastWarning = -Infinity;
  const warn = () => {
    if (Date.now() - lastWarning < 60000) return;
    lastWarning = Date.now();
    process.stderr.write('NMS: Logdateien konnten nicht vollständig geschrieben oder archiviert werden.\n');
  };
  const clean = () => {
    try { if (prune(root, safePolicy(root))) warn(); } catch { warn(); }
  };
  const sink = name => {
    if (!logName.test(name)) throw Error('Ungültiger Logname.');
    const file = path.join(root, 'logs', name);
    let fd, size = 0, pending = Buffer.alloc(0), retryAfter = 0;
    const close = () => {
      if (fd !== undefined) fs.closeSync(fd);
      fd = undefined;
    };
    const append = chunk => {
      if (!chunk.length) return;
      if (fd === undefined) {
        fd = fs.openSync(file, 'a');
        size = fs.fstatSync(fd).size;
      }
      if (size && size + chunk.length > bytesPerFile && Date.now() >= retryAfter) {
        close();
        try { archive(root, [{file}]); clean(); }
        catch { retryAfter = Date.now() + 30000; warn(); }
        fd = fs.openSync(file, 'a');
        size = fs.fstatSync(fd).size;
      }
      for (let offset = 0; offset < chunk.length;) {
        const written = fs.writeSync(fd, chunk, offset, chunk.length - offset);
        if (!written) throw Error('Leerer Log-Schreibvorgang.');
        offset += written;
        size += written;
      }
    };
    const finish = () => {
      try { append(pending); } catch { warn(); }
      finally { pending = Buffer.alloc(0); close(); }
    };
    const stream = new Writable({
      write(chunk, _encoding, done) {
        const bytes = pending.length ? Buffer.concat([pending, chunk]) : chunk;
        const newline = bytes.lastIndexOf(10) + 1;
        const end = newline || (bytes.length > 256 * 1024 ? bytes.length : 0);
        pending = end === bytes.length ? Buffer.alloc(0) : Buffer.from(bytes.subarray(end));
        try { append(bytes.subarray(0, end)); } catch { warn(); }
        done();
      },
      final(done) { finish(); done(); },
    });
    streams.push(finish);
    return stream;
  };
  return {sink, clean, close: () => { for (const finish of streams) finish(); }};
}

function connectChildLogs(child, writer, name) {
  for (const [source, ending] of [[child.stdout, 'out'], [child.stderr, 'error']]) {
    source.on('error', () => {});
    source.pipe(writer.sink(name + '-' + ending + '.log'));
  }
}

function captureRouter(root, exe, args) {
  const writer = createLogWriter(root);
  const child = spawn(exe, args, {cwd: root, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe']});
  connectChildLogs(child, writer, 'router');
  child.once('spawn', () => {
    try { fs.writeFileSync(path.join(root, 'config', 'router.pid'), String(child.pid)); }
    catch (error) { child.kill(); process.stderr.write(error.message + '\n'); process.exitCode = 1; }
  });
  child.once('error', error => { process.stderr.write(error.message + '\n'); process.exitCode = 1; });
  child.once('close', code => { writer.close(); process.exitCode ||= code ?? 1; });
}

function cli([action, root, ...args]) {
  if (!root || !fs.statSync(path.join(root, 'config')).isDirectory()) throw Error('Serverkonfiguration ist nicht verfügbar.');
  if (action === 'archive-start') return start(root);
  if (action === 'capture-router') return captureRouter(root, args[0], args.slice(1));
  let retained = 0;
  if (action === 'save') {
    const policy = validate({days: Number(args[0]), limitMiB: Number(args[1])});
    const file = settingsPath(root), temporary = file + '.' + randomUUID() + '.tmp';
    try {
      fs.writeFileSync(temporary, JSON.stringify(policy), {flag: 'wx'});
      fs.renameSync(temporary, file);
    } finally { try { fs.unlinkSync(temporary); } catch {} }
    retained = prune(root, policy);
  } else if (action === 'clear') {
    retained = prune(root, safePolicy(root), {all: true});
  } else if (action !== 'status') throw Error('Unbekannte Log-Aktion.');
  const {active, archived} = logFiles(root);
  const total = list => list.reduce((sum, item) => sum + item.bytes, 0);
  process.stdout.write(JSON.stringify({
    ...safePolicy(root), activeBytes: total(active), archiveBytes: total(archived), archiveFiles: archived.length, retained,
  }));
}

if (require.main === module) {
  try { cli(process.argv.slice(2)); }
  catch { process.stderr.write('Log-Aktion fehlgeschlagen.\n'); process.exitCode = 1; }
}

module.exports = {createLogWriter, connectChildLogs, prune, start, readPolicy, recentArchive, cli};
