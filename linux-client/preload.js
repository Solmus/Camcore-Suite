'use strict';

const { contextBridge, ipcRenderer } = require('electron');

function subscribe(channel, callback) {
  const listener = (_event, ...args) => callback(...args);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
}

contextBridge.exposeInMainWorld('electronAPI', {
  platform: 'linux',

  getState: () => ipcRenderer.invoke('camcore:get-state'),
  getLocalInfo: () => ipcRenderer.invoke('camcore:get-local-info'),

  connect: (target) => ipcRenderer.invoke('camcore:connect', target),
  connectManual: (value) => ipcRenderer.invoke('camcore:connect-manual', value),
  disconnect: () => ipcRenderer.send('camcore:disconnect'),
  setAutoConnect: (value) => ipcRenderer.send('camcore:set-auto', value),
  refresh: () => ipcRenderer.send('camcore:refresh'),
  setStreamAspect: (ratio) => ipcRenderer.send('camcore:set-stream-aspect', ratio),

  control: (payload) => ipcRenderer.send('camcore:control', payload),

  enableVirtualCam: () => ipcRenderer.invoke('camcore:enable-virtual-cam'),

  ackFrame: () => ipcRenderer.send('camcore:frame-ack'),

  onMedia: (callback) => subscribe('camcore:media', callback),
  onStatus: (callback) => subscribe('camcore:status', callback),
  onDevices: (callback) => subscribe('camcore:devices', callback),
  onStats: (callback) => subscribe('camcore:stats', callback),
  onVirtualCam: (callback) => subscribe('camcore:virtualcam', callback),
  onProducerStatus: (callback) => subscribe('camcore:producer-status', callback),
  onStreamOrientation: (callback) => subscribe('camcore:stream-orientation', callback),
  onActive: (callback) => subscribe('camcore:active', callback),
  onAuto: (callback) => subscribe('camcore:auto', callback),
  onRemoteShutdown: (callback) => subscribe('camcore:remote-shutdown', callback),

  openExternal: (url) => ipcRenderer.send('camcore:open-external', url),
  openReadme: () => ipcRenderer.send('camcore:open-readme', null),
  shutdownSession: () => ipcRenderer.send('camcore:shutdown-session'),
  closeApp: () => ipcRenderer.send('camcore:close-app')
});
