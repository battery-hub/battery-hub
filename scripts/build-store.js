// Builds the Microsoft Store package (MSIX) into dist/store. The normal installer is untouched.
//
//   npm run store         the package to upload in Partner Center. Unsigned: the Store signs it.
//   npm run store:test    a copy to try on this PC first (packaging/store/test-install.ps1). Never
//                         upload this one.
//
// The test copy is signed with a test certificate made on this PC (kept in dist/store/test-cert,
// never committed). Windows installs a signed package only, and trusts this one only after
// test-install.ps1 has added the certificate (with your OK, as admin).
//
// The Store identity comes from packaging/store/identity.js.
const { execFileSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const ROOT = path.join(__dirname, '..');
const OUT = path.join(ROOT, 'dist', 'store');
const { version } = require('../package.json');
const { IDENTITY, isPlaceholder } = require('../packaging/store/identity');

const TEST = process.argv.includes('--test');

// The test certificate. Its subject must be the package's Publisher, or Windows refuses it.
const CERT_DIR = path.join(OUT, 'test-cert');
const PFX = path.join(CERT_DIR, 'battery-hub-test.pfx');
const CER = path.join(CERT_DIR, 'battery-hub-test.cer');
const PFX_PASSWORD = 'battery-hub-test'; // a throwaway certificate that only this PC may trust

function powershell(script) {
  return execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8' }).trim();
}

function makeTestCertificate() {
  const subjectFile = path.join(CERT_DIR, 'subject.txt');
  if (fs.existsSync(PFX) && fs.existsSync(subjectFile) && fs.readFileSync(subjectFile, 'utf8') === IDENTITY.publisher) return;
  fs.mkdirSync(CERT_DIR, { recursive: true });
  // For code signing only (1.3.6.1.5.5.7.3.3), not a CA. In the user's store only long enough to export.
  powershell(`
    $c = New-SelfSignedCertificate -Type Custom -Subject '${IDENTITY.publisher.replace(/'/g, "''")}' -KeyUsage DigitalSignature \`
      -FriendlyName 'Battery Hub test package (this PC only)' -CertStoreLocation Cert:\\CurrentUser\\My \`
      -NotAfter (Get-Date).AddYears(2) -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
    $p = ConvertTo-SecureString -String '${PFX_PASSWORD}' -Force -AsPlainText
    Export-PfxCertificate -Cert $c -FilePath '${PFX}' -Password $p | Out-Null
    Export-Certificate -Cert $c -FilePath '${CER}' | Out-Null
    Remove-Item -Path ('Cert:\\CurrentUser\\My\\' + $c.Thumbprint)
  `);
  fs.writeFileSync(subjectFile, IDENTITY.publisher);
  console.log(`Made a test certificate for ${IDENTITY.publisher}`);
}

// signtool from the newest Windows SDK on this PC.
function findSigntool() {
  const kits = path.join(process.env['ProgramFiles(x86)'] || 'C:\\Program Files (x86)', 'Windows Kits', '10', 'bin');
  const versions = fs.existsSync(kits) ? fs.readdirSync(kits).filter((v) => /^10\./.test(v)).sort((a, b) => b.localeCompare(a, undefined, { numeric: true })) : [];
  for (const v of versions) {
    const tool = path.join(kits, v, 'x64', 'signtool.exe');
    if (fs.existsSync(tool)) return tool;
  }
  throw new Error('signtool.exe not found: install the Windows SDK to sign the test package');
}

async function main() {
  execFileSync(process.execPath, [path.join(__dirname, 'build-batteries.js')], { stdio: 'inherit' });
  execFileSync(process.execPath, [path.join(__dirname, 'build-taskbar.js')], { stdio: 'inherit' });
  if (!fs.existsSync(path.join(ROOT, 'src', 'main', 'startup-task.exe'))) {
    throw new Error('src/main/startup-task.exe was not built: "Launch at login" would not work in the Store copy');
  }
  const config = require('../packaging/store/store.config.js');
  if (TEST) config.appx = { ...config.appx, artifactName: 'Battery-Hub-Store-${version}-TEST.${ext}' };
  const builder = require('electron-builder');
  await builder.build({
    config,
    targets: builder.Platform.WINDOWS.createTarget(['appx'], builder.Arch.x64),
    publish: 'never',
  });
  const appx = path.join(OUT, `Battery-Hub-Store-${version}${TEST ? '-TEST' : ''}.appx`);
  if (!fs.existsSync(appx)) throw new Error(`electron-builder made no ${appx}`);
  const msix = appx.replace(/\.appx$/, '.msix'); // the same format; Partner Center expects this name
  fs.renameSync(appx, msix);

  if (TEST) {
    makeTestCertificate();
    execFileSync(findSigntool(), ['sign', '/fd', 'SHA256', '/f', PFX, '/p', PFX_PASSWORD, msix], { stdio: 'inherit' });
    console.log(`\nBuilt ${path.relative(ROOT, msix)} for this PC only. Install it with:\n  powershell -ExecutionPolicy Bypass -File packaging/store/test-install.ps1 install`);
  } else {
    console.log(`\nBuilt ${path.relative(ROOT, msix)}: upload this file in Partner Center.`);
    if (isPlaceholder()) console.log('Note: packaging/store/identity.js still holds the placeholders, so the Store would refuse this package.');
  }
}

main().catch((e) => { console.error(e.message || e); process.exit(1); });
