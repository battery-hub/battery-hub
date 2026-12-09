const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('batteryHub', {
  // devices
  listLiveDevices: () => ipcRenderer.invoke('devices:list-live'),
  listSavedDevices: () => ipcRenderer.invoke('devices:list-saved'),
  addDevice: (payload) => ipcRenderer.invoke('devices:add', payload),
  removeDevice: (id) => ipcRenderer.invoke('devices:remove', id),
  renameDevice: (id, name) => ipcRenderer.invoke('devices:rename', { id, name }),
  setDeviceIcon: (id, icon) => ipcRenderer.invoke('devices:set-icon', { id, icon }),
  setDeviceAlert: (id, threshold) => ipcRenderer.invoke('devices:set-alert', { id, threshold }),
  setDeviceStaleAlert: (id, days) => ipcRenderer.invoke('devices:set-stale-alert', { id, days }),
  setDeviceHidden: (id, hidden) => ipcRenderer.invoke('devices:set-hidden', { id, hidden }),
  reorderDevices: (ids) => ipcRenderer.invoke('devices:reorder', ids),
  capture: (id) => ipcRenderer.invoke('devices:capture', id),
  cancelCapture: () => ipcRenderer.invoke('devices:cancel-capture'),
  pollNow: () => ipcRenderer.invoke('devices:poll-now'),
  onBatteryUpdate: (cb) => {
    const listener = (evt, data) => cb(data);
    ipcRenderer.on('battery-update', listener);
    return () => ipcRenderer.removeListener('battery-update', listener);
  },

  onDevicesChanged: (cb) => ipcRenderer.on('devices-changed', () => cb()),

  // settings
  getSettings: () => ipcRenderer.invoke('settings:get'),
  setSettings: (patch) => ipcRenderer.invoke('settings:set', patch),

  // updates / app info
  getVersion: () => ipcRenderer.invoke('app:version'),
  checkForUpdates: () => ipcRenderer.invoke('app:check-updates'),
  installUpdate: () => ipcRenderer.invoke('app:install-update'),
  onUpdateEvent: (cb) => {
    const listener = (evt, data) => cb(data);
    ipcRenderer.on('update-event', listener);
    return () => ipcRenderer.removeListener('update-event', listener);
  },
  openExternal: (url) => ipcRenderer.invoke('app:open-external', url),
  runSupportCheck: () => ipcRenderer.invoke('support:run'),
  deviceReport: (request) => ipcRenderer.invoke('support:device-report', request),
  worksReport: (id) => ipcRenderer.invoke('support:works-report', id),
  isUnconfirmed: (id) => ipcRenderer.invoke('support:is-unconfirmed', id),
  markReported: (hardware) => ipcRenderer.invoke('support:mark-reported', hardware),
  relayAvailable: () => ipcRenderer.invoke('support:relay-available'),
  sendDirect: (form, hardware) => ipcRenderer.invoke('support:send-direct', form, hardware),
  myReports: () => ipcRenderer.invoke('support:my-reports'),
  replyToReport: (number, text) => ipcRenderer.invoke('support:reply', number, text),
  onShowMyReports: (cb) => ipcRenderer.on('show-my-reports', () => cb()),

  localTools: () => ipcRenderer.invoke('local-tools:list'),
  runLocalTool: (id) => ipcRenderer.send('local-tools:run', id),

  // tray flyout
  getFlyoutData: () => ipcRenderer.invoke('flyout:data'),
  onFlyoutData: (cb) => ipcRenderer.on('flyout-data', (evt, data) => cb(data)),
  onFlyoutOpen: (cb) => ipcRenderer.on('flyout-open', (evt, animated) => cb(animated)),
  onFlyoutClose: (cb) => ipcRenderer.on('flyout-close', () => cb()),
  hideFlyout: () => ipcRenderer.send('flyout:hide'),
  openApp: () => ipcRenderer.send('flyout:open-app'),

  // taskbar strip
  getTaskbarData: () => ipcRenderer.invoke('taskbar:data'),
  onTaskbarData: (cb) => {
    const listener = (evt, data) => cb(data);
    ipcRenderer.on('taskbar-data', listener);
    return () => ipcRenderer.removeListener('taskbar-data', listener);
  },
  taskbarSize: (size) => ipcRenderer.send('taskbar:size', size),
  taskbarOpenApp: () => ipcRenderer.send('taskbar:open-app'),

  // window / app
  minimizeWindow: () => ipcRenderer.send('window:minimize'),
  closeWindow: () => ipcRenderer.send('window:close'),
  quitApp: () => ipcRenderer.send('app:quit'),
});
