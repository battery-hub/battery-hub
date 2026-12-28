// Names a card gets while the device's own name can't be read. A card saved under one of these takes
// the name the device list gives it later (poller.js): a Razer id without a product string (#336), or a
// Logitech receiver's paired device whose name the receiver didn't give in time.
const UNKNOWN_DEVICE = 'Unknown device';
const LOGITECH_KINDS = { 1: 'Logitech keyboard', 2: 'Logitech mouse' };
const LOGITECH_DEVICE = 'Logitech device';

const PLACEHOLDERS = new Set([UNKNOWN_DEVICE, ...Object.values(LOGITECH_KINDS), LOGITECH_DEVICE]);
const isPlaceholderName = (name) => PLACEHOLDERS.has(String(name || ''));

module.exports = { UNKNOWN_DEVICE, LOGITECH_KINDS, LOGITECH_DEVICE, isPlaceholderName };
