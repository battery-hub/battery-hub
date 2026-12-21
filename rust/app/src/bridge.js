// window.batteryHub for the existing dashboard and flyout pages (src/renderer), the same API the
// Electron preload script (src/main/preload.js) exposes, carried over Tauri's IPC instead.
(() => {
  if (window.batteryHub) return;
  // No browser menu (Back, Reload, Print) on a right-click; copy and paste stay where there is text.
  window.addEventListener('contextmenu', (e) => {
    const text = e.target.closest && e.target.closest('input, textarea, [contenteditable="true"]');
    if (!text && !String(window.getSelection() || '')) e.preventDefault();
  });
  const tauri = () => window.__TAURI__;
  // Electron rejects with an Error; Tauri with the command's error text. The pages read e.message.
  const invoke = (cmd, args) =>
    tauri().core.invoke(cmd, args || {}).catch((err) => {
      throw err instanceof Error ? err : new Error(String(err));
    });
  // Returns an unsubscribe function at once, like ipcRenderer.removeListener.
  const on = (name, cb) => {
    let unlisten = null;
    let dropped = false;
    tauri().event.listen(name, (e) => cb(e.payload)).then((fn) => {
      if (dropped) fn();
      else unlisten = fn;
    });
    return () => {
      dropped = true;
      if (unlisten) unlisten();
    };
  };

  window.batteryHub = {
    // devices
    listLiveDevices: () => invoke('devices_list_live'),
    listSavedDevices: () => invoke('devices_list_saved'),
    addDevice: (payload) => invoke('devices_add', { payload }),
    removeDevice: (id) => invoke('devices_remove', { id }),
    renameDevice: (id, name) => invoke('devices_rename', { id, name }),
    setDeviceIcon: (id, icon) => invoke('devices_set_icon', { id, icon }),
    setDeviceAlert: (id, threshold) => invoke('devices_set_alert', { id, threshold }),
    setDeviceStaleAlert: (id, days) => invoke('devices_set_stale_alert', { id, days }),
    setDeviceHidden: (id, hidden) => invoke('devices_set_hidden', { id, hidden }),
    reorderDevices: (ids) => invoke('devices_reorder', { ids }),
    capture: (id) => invoke('devices_capture', { id }),
    cancelCapture: () => invoke('devices_cancel_capture'),
    pollNow: () => invoke('devices_poll_now'),
    onBatteryUpdate: (cb) => on('battery-update', cb),
    onDevicesChanged: (cb) => { on('devices-changed', () => cb()); },

    // settings
    getSettings: () => invoke('settings_get'),
    setSettings: (patch) => invoke('settings_set', { patch }),

    // updates / app info
    getVersion: () => invoke('app_version'),
    checkForUpdates: () => invoke('app_check_updates'),
    installUpdate: () => invoke('app_install_update'),
    onUpdateEvent: (cb) => on('update-event', cb),
    openExternal: (url) => invoke('app_open_external', { url }),
    runSupportCheck: () => invoke('support_run'),
    deviceReport: (request) => invoke('support_device_report', { request }),
    worksReport: (id) => invoke('support_works_report', { id }),
    isUnconfirmed: (id) => invoke('support_is_unconfirmed', { id }),
    markReported: (hardware) => invoke('support_mark_reported', { hardware }),
    relayAvailable: () => invoke('support_relay_available'),
    sendDirect: (form, hardware) => invoke('support_send_direct', { form, hardware }),
    myReports: () => invoke('support_my_reports'),
    replyToReport: (number, text) => invoke('support_reply', { number, text }),
    onShowMyReports: (cb) => { on('show-my-reports', () => cb()); },

    // personal test tools exist only in a developer's Electron checkout
    localTools: () => Promise.resolve(null),
    runLocalTool: () => {},

    // tray flyout
    getFlyoutData: () => invoke('flyout_data'),
    onFlyoutData: (cb) => { on('flyout-data', cb); },
    onFlyoutOpen: (cb) => { on('flyout-open', cb); },
    onFlyoutClose: (cb) => { on('flyout-close', () => cb()); },
    hideFlyout: () => { invoke('flyout_hide'); },
    openApp: () => { invoke('flyout_open_app'); },

    // window / app
    minimizeWindow: () => { invoke('window_minimize'); },
    closeWindow: () => { invoke('window_close'); },
    quitApp: () => { invoke('app_quit'); },
  };

  // Electron moves a frameless window by its "-webkit-app-region: drag" title bar (and maximizes it
  // on a double click there); WebView2 doesn't, so do it here.
  const regionOf = (target) => {
    for (let el = target; el && el.nodeType === 1; el = el.parentElement) {
      const region = getComputedStyle(el).getPropertyValue('-webkit-app-region').trim();
      if (region === 'no-drag') return 'no-drag';
      if (region === 'drag') return 'drag';
    }
    return null;
  };
  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || e.detail > 1 || regionOf(e.target) !== 'drag') return;
    e.preventDefault();
    invoke('window_drag');
  }, true);
  document.addEventListener('dblclick', (e) => {
    if (regionOf(e.target) === 'drag') invoke('window_toggle_maximize');
  }, true);
})();
