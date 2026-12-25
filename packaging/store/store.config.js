// electron-builder settings for the Microsoft Store package (MSIX). Used by `npm run store`
// (scripts/build-store.js). The normal installer (`npm run dist`) keeps using "build" in package.json.

const base = require('../../package.json').build;
// The Store identity (the values to paste from Partner Center) lives in identity.js.
const { IDENTITY } = require('./identity');

module.exports = {
  ...base,
  // The Store updates the app, so no update feed (latest.yml) is written or uploaded.
  publish: null,
  directories: {
    output: 'dist/store',
    // electron-builder takes the Start menu and Store tiles from here (appx/*.png).
    buildResources: 'packaging/store',
  },
  win: {
    ...base.win,
    target: [{ target: 'appx', arch: ['x64'] }],
  },
  appx: {
    ...IDENTITY,
    applicationId: 'BatteryHub',
    backgroundColor: 'transparent',
    showNameOnTiles: false,
    languages: ['en-US', 'es', 'zh-CN', 'he', 'pt-BR', 'ru', 'id-ID'],
    // Our own template: the startup task and the Bluetooth capability (see the file).
    customManifestPath: 'AppxManifest.xml', // packaging/store/AppxManifest.xml
    // Windows 10 1809 or later. MaxVersionTested is the Windows this was tested on.
    minVersion: '10.0.17763.0',
    maxVersionTested: '10.0.26100.0',
    artifactName: 'Battery-Hub-Store-${version}.${ext}',
  },
};
