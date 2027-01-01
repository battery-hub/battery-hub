const test = require('node:test');
const assert = require('node:assert');
const { execFileSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { build, CSC } = require('../scripts/build-taskbar');

const skip = process.platform !== 'win32' || !fs.existsSync(CSC);

test('the taskbar window builds, and its placement maths hold', { skip }, () => {
  build();
  const exe = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'bh-taskbar-')), 'Tests.exe');
  execFileSync(CSC, ['/nologo', '/warnaserror', `/out:${exe}`,
    path.join(__dirname, '..', 'src', 'taskbar', 'Core.cs'), path.join(__dirname, 'taskbar', 'Tests.cs')]);
  assert.match(execFileSync(exe, { encoding: 'utf8' }), /All tests passed/);
});
