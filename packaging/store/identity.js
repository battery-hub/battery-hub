// The Microsoft Store identity of Battery Hub. The ONLY place to change it.
// Used by store.config.js (the package) and scripts/build-store.js (the test certificate).
//
// =====================================================================================
//  STORE IDENTITY, from Partner Center > Apps and games > Battery Hub for Windows >
//  Product management > Product identity (docs-internal/STORE.md walks through it).
// =====================================================================================
const IDENTITY = {
  // "Package/Identity/Name"
  identityName: 'BatteryHub.BatteryHubforWindows',
  // "Package/Identity/Publisher"
  publisher: 'CN=6FA51291-ECA5-4825-BF4A-4CAA12D5D534',
  // "Package/Properties/PublisherDisplayName": the publisher name shown in the Store
  publisherDisplayName: 'Battery Hub',
  // The product name reserved in Partner Center ("BatteryHub" was taken). The package's name
  // must be exactly a reserved name, so the Start menu shows this too; the app itself still
  // calls itself Battery Hub.
  displayName: 'Battery Hub for Windows',
};
// =====================================================================================

// True while the values above are still the placeholders.
const isPlaceholder = () => IDENTITY.identityName.startsWith('PLACEHOLDER') || /^CN=0{8}-/.test(IDENTITY.publisher);

module.exports = { IDENTITY, isPlaceholder };
