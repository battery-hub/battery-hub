const test = require('node:test');
const assert = require('node:assert');
const { BH_STRINGS } = require('../src/renderer/i18n-strings');
const { BH_LANGS, resolveLanguage, bhTranslate } = require('../src/renderer/i18n-core');

test('French is a language of its own and follows a French Windows', () => {
  assert.ok(BH_LANGS.includes('fr'));
  assert.equal(resolveLanguage('fr', 'en-US'), 'fr');
  for (const locale of ['fr', 'fr-FR', 'fr-CA', 'fr_BE']) assert.equal(resolveLanguage('system', locale), 'fr', locale);
  assert.equal(resolveLanguage('system', 'fy-NL'), 'en');
});

test('French has every text the other languages have', () => {
  const missing = Object.keys(BH_STRINGS.pt).filter((k) => !(k in BH_STRINGS.fr));
  assert.deepEqual(missing, []);
  const extra = Object.keys(BH_STRINGS.fr).filter((k) => !(k in BH_STRINGS.pt));
  assert.deepEqual(extra, []);
  for (const [en, fr] of Object.entries(BH_STRINGS.fr)) {
    assert.ok(fr && fr.trim(), en);
    assert.ok(!fr.includes('—'), `${en}: no em dash in the French`);
  }
});

test('the texts with numbers or names in them are in French too', () => {
  const examples = {
    'Updated 5m ago': 'Mis à jour il y a 5 min',
    '16h ago': 'il y a 16 h',
    '~1d 16h left': 'Encore ~1 j 16 h',
    '~7h left': 'Encore ~7 h',
    '2.5% a day': '2,5 % par jour',
    'Same as Settings (20%)': 'Comme dans les paramètres (20 %)',
    'Same as Settings (1 day)': 'Comme dans les paramètres (1 jour)',
    'Same as Settings (3 days)': 'Comme dans les paramètres (3 jours)',
    'Charging, 40%': 'En charge, 40 %',
    '1 hidden device': '1 appareil masqué',
    '2 hidden devices': '2 appareils masqués',
    'Corsair · 2 channels': 'Corsair · 2 canaux',
    'Update available: v2.1.5': 'Mise à jour disponible : v2.1.5',
    'MX Anywhere 3S is at 15%. Time to charge.': 'MX Anywhere 3S : 15 %. Il est temps de le recharger.',
    'Working: found 1 device in 82 ms.': 'Fonctionne : 1 appareil trouvé en 82 ms.',
    'Last read 4 days ago.': 'Dernier relevé il y a 4 jours.',
    'Last read just now.': 'Dernier relevé à l\'instant.',
    'Channel 0xff00, input report 1, seen 12 times': 'Canal 0xff00, rapport d\'entrée 1, vu 12 fois',
    'Scan failed: This device is no longer saved': 'L\'analyse a échoué : Cet appareil n\'est plus enregistré',
    'Open report #25': 'Ouvrir le rapport n° 25',
  };
  for (const [en, fr] of Object.entries(examples)) assert.equal(bhTranslate(en, 'fr'), fr, en);
  assert.ok(bhTranslate('The scan takes 45 seconds. While it runs, turn the device off and on once or twice, because many devices only report their battery at power on. If the device has its own app, keep it open.', 'fr').startsWith('L\'analyse dure 45 secondes.'));
});

test('every sentence the other languages translate by pattern has a French form', () => {
  // Each English sentence that Portuguese reads through a pattern (not the table) must change in French.
  const sentences = [
    'Update ready: v2.1.5', // "Version 2.1.4" is the same in French 'Set up AULA F87 Pro', 'K65: open details',
    'Pad is charging (55%).', 'Pad is charged (100%).',
    'Pad: last reading 2 days ago. The next one comes when Battery Hub can read it again.',
    'All 912 files match what was shipped.', '3 of 312 files are missing or changed.',
    'You have 2.1.4, the latest version.', 'You have 2.1.3. The latest is 2.1.4.',
    "You have 2.1.4. Couldn't reach GitHub to compare.",
    'Working: Windows has a battery reading for 2 devices.', '3 in the last week.',
    "None in the last week. The app was ended from outside 2 times (Windows shutting down, or ended in Task Manager), which isn't counted.",
    "Didn't answer, so it may be asleep. Last read 5 min ago.", "Can't read it: timeout",
    "The check couldn't finish: timeout",
    'Opens GitHub with the report filled in. Nothing is posted until you submit it there. You need a free GitHub account. Issues are public, so your user name, device serials and Bluetooth details are left out.',
    'Someone with the same device opened report #25. Add yours to it instead of starting a new one.',
    'This device was looked at in report #25, which has the answer. Add yours there if something changed.',
    'Battery Hub opened a report on it #25. Add anything new as a comment there.',
    'Scan again. This problem may already be fixed. Update, then scan again.',
    "The report couldn't be made: timeout", "The form couldn't be opened: timeout",
    'Opens GitHub with the device filled in, so it can be listed and built in for everyone. Nothing is posted until you submit it there. Update first',
    'Battery from 80% to 60%, between 55% and 82%. Use the arrow keys to read each point.',
    '~3h 20m', '1.5% an hour',
  ];
  for (const s of sentences) {
    assert.notEqual(bhTranslate(s, 'pt'), s, `pt reads it: ${s}`);
    assert.notEqual(bhTranslate(s, 'fr'), s, `fr reads it: ${s}`);
    assert.ok(!bhTranslate(s, 'fr').includes('—'), s);
  }
});
