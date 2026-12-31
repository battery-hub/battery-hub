const kysona = require('./kysona');
const compx = require('./compx');
const mchose = require('./mchose');
const mchoseMouse = require('./mchose-mouse');
const sinowealth = require('./sinowealth');
const beken = require('./beken');
const bitmouse = require('./bitmouse');
const yjx = require('./yjx');
const inzone = require('./inzone');
const inzoneSerial = require('./inzone-serial');
const atkHoltek = require('./atk-holtek');
const rogOmni = require('./rog-omni');
const tabled = require('./tabled');
const hs6209 = require('./hs6209');
const hidpp = require('./hidpp');
const razer = require('./razer');
const barracudaX = require('./barracuda-x');
const logitechF2 = require('./logitech-f2');
const logitechG435 = require('./logitech-g435');
const hyperxInstantPair = require('./hyperx-instant-pair');
const pulse3d = require('./pulse3d');
const atkSerial = require('./atk-serial');
const krakenSerial = require('./kraken-serial');
const playstation = require('./playstation');
const audeze = require('./audeze');
const elecom = require('./elecom');
const akko = require('./akko');
const cherry = require('./cherry');
const rapoo = require('./rapoo');
const gloriousV2 = require('./glorious-v2');
const rawm = require('./rawm');
const gearhub = require('./gearhub');
const bytech = require('./bytech');
const bytech8k = require('./bytech-8k');
const msiGm41 = require('./msi-gm41');
const bloody = require('./bloody');
const darmoshark = require('./darmoshark');
const cosmicByte = require('./cosmic-byte');
const zowie = require('./zowie');
const turtleBeach = require('./turtle-beach');
const corsairNxp = require('./corsair-nxp');
const nintendo = require('./nintendo');
const controllers = require('./controllers');
const ultimate24g = require('./ultimate-24g');
const generic = require('./generic');

// Auto-detected protocols, checked in order. Logitech headsets are in the table, so it comes
// before the general Logitech driver. The Compx keyboard receiver shares its vendor id with the
// Kysona mice, so it comes first. CHERRY UWB keyboards (e.g. K63W Pro) share the 0xFF1C/0x0092
// collection with Akko/Telink and older CHERRY 0x1A devices, so cherry comes first. The INZONE
// Buds dongle shares Sony's vendor id with the PlayStation controllers; each claims only its own
// product ids. The ATK N9 headsets are read over their dongle's serial port, so they come before the
// drivers that would try their HID collections. ATK's 8K keyboard receivers (bytech8k) share 373b with
// the Kysona mice, so bytech8k comes before kysona.
const knownDrivers = [atkSerial, krakenSerial, compx, bytech8k, kysona, mchose, mchoseMouse, sinowealth, beken, bitmouse, yjx, cherry, akko, rapoo, gloriousV2, rawm, gearhub, bytech, msiGm41, bloody, darmoshark, cosmicByte, zowie, turtleBeach, corsairNxp, atkHoltek, rogOmni, hs6209, tabled, audeze, barracudaX, logitechF2, logitechG435, hyperxInstantPair, pulse3d, razer, inzone, inzoneSerial, playstation, nintendo, ultimate24g, controllers, elecom, hidpp];
const byId = new Map(knownDrivers.map((d) => [d.id, d]));

function detectDriver(logicalDevice) {
  return knownDrivers.find((d) => d.matches(logicalDevice)) || null;
}

function driverById(id) {
  return byId.get(id) || generic;
}

module.exports = { generic, detectDriver, driverById };
