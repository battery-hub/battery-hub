// Builds the taskbar readout (src/taskbar) with the C# compiler that ships with Windows, into
// assets/taskbar/TaskbarStrip.exe. Nothing to do on other systems.
const { execFileSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..');
const FX = path.join(process.env.WINDIR || 'C:\\Windows', 'Microsoft.NET', 'Framework64', 'v4.0.30319');
const CSC = path.join(FX, 'csc.exe');

function build() {
  if (process.platform !== 'win32') return;
  const out = path.join(ROOT, 'assets', 'taskbar', 'TaskbarStrip.exe');
  fs.mkdirSync(path.dirname(out), { recursive: true });
  const wpf = ['PresentationFramework', 'PresentationCore', 'WindowsBase'].map((n) => `/r:${path.join(FX, 'WPF', `${n}.dll`)}`);
  const sources = ['Core.cs', 'Cell.cs', 'Tip.cs', 'Strip.cs'].map((f) => path.join(ROOT, 'src', 'taskbar', f));
  execFileSync(CSC, ['/nologo', '/warnaserror', '/target:winexe', `/out:${out}`, `/win32manifest:${path.join(ROOT, 'src', 'taskbar', 'app.manifest')}`, ...wpf,
    '/r:System.Xaml.dll', '/r:System.Web.Extensions.dll', '/r:System.Windows.Forms.dll', '/r:System.Drawing.dll',
    ...sources], { stdio: 'inherit' });
}

module.exports = { build, CSC };
if (require.main === module) build();
