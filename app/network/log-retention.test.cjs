'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const {finished} = require('node:stream/promises');
const {execFileSync} = require('node:child_process');
const path = require('node:path');
const os = require('node:os');
const {createLogWriter, prune, start, readPolicy, recentArchive} = require('./log-retention.cjs');
const MiB = 1024 ** 2;
const day = 86400000;

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'nms-logs-'));
  fs.mkdirSync(path.join(root, 'config'));
  fs.mkdirSync(path.join(root, 'logs'));
  t.after(() => fs.rmSync(root, {recursive: true, force: true}));
  return root;
}

function previous(root, stamp, name, size, modified) {
  const dir = path.join(root, 'logs', 'archive', stamp);
  fs.mkdirSync(dir, {recursive: true});
  const file = path.join(dir, name);
  fs.writeFileSync(file, '');
  fs.truncateSync(file, size);
  if (modified) fs.utimesSync(file, modified, modified);
  return file;
}

test('rotates the active log without splitting a diagnostic line across files', async t => {
  const root = fixture(t);
  const writer = createLogWriter(root, 32);
  const out = writer.sink('https-out.log');
  out.write('NMS_API {"request');
  out.write('Id":"first"}\n');
  out.end('NMS_API {"requestId":"next"}\n');
  await finished(out);
  const current = path.join(root, 'logs', 'https-out.log');
  assert.equal(fs.readFileSync(recentArchive(current), 'utf8'), 'NMS_API {"requestId":"first"}\n');
  assert.equal(fs.readFileSync(current, 'utf8'), 'NMS_API {"requestId":"next"}\n');
});

test('applies age and size limits and keeps active logs, unrelated files and linked directories', t => {
  const root = fixture(t);
  const now = new Date();
  const aged = previous(root, '20251101-000000-000-11111111', 'https-out.log', 1, new Date(now - 31 * day));
  const oldest = previous(root, '20251211-000000-000-22222222', 'router-gpu-5-out.log', 20 * MiB, new Date(now - day));
  const newest = previous(root, '20251212-000000-000-33333333', 'https-error.log', 20 * MiB, now);
  const unrelated = path.join(path.dirname(newest), 'keep.txt');
  const active = path.join(root, 'logs', 'https-out.log');
  fs.writeFileSync(unrelated, 'keep');
  fs.writeFileSync(active, 'current');
  const other = path.join(root, 'other');
  fs.mkdirSync(other);
  const external = path.join(other, 'https-out.log');
  fs.writeFileSync(external, 'outside log scope');
  fs.symlinkSync(other, path.join(root, 'logs', 'archive', '20251213-000000-000-44444444'), 'junction');
  assert.equal(prune(root, {days:30,limitMiB:32}, {now:now.getTime()}), 0);
  assert.ok(!fs.existsSync(aged) && !fs.existsSync(oldest));
  assert.ok(fs.existsSync(newest));
  assert.equal(prune(root, readPolicy(root), {all:true}), 0);
  assert.ok(!fs.existsSync(newest));
  assert.equal(fs.readFileSync(active, 'utf8'), 'current');
  assert.equal(fs.readFileSync(unrelated, 'utf8'), 'keep');
  assert.equal(fs.readFileSync(external, 'utf8'), 'outside log scope');
});

test('archives logs on startup and saves, reloads and clears retention via the local command', t => {
  const root = fixture(t);
  const current = path.join(root, 'logs', 'router-gpu-5-out.log');
  fs.writeFileSync(current, 'test GPU 5\n');
  start(root);
  assert.ok(!fs.existsSync(current));
  assert.equal(fs.readFileSync(recentArchive(current), 'utf8'), 'test GPU 5\n');
  const script = path.join(__dirname, 'log-retention.cjs');
  const cli = (verb, ...values) => JSON.parse(execFileSync(process.execPath, [script, verb, root, ...values], {encoding:'utf8'}));
  assert.equal(cli('status').limitMiB, 500);
  assert.equal(cli('save', '7', '80').limitMiB, 80);
  assert.equal(cli('save', '14', '64').days, 14);
  assert.equal(cli('status').archiveFiles, 1);
  assert.equal(cli('clear').archiveFiles, 0);
  assert.deepEqual(readPolicy(root), {days:14,limitMiB:64});
});
