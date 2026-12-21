'use strict';

/*
 * Camcore Client V1.14 (Rust) - ponte entre a interface original
 * (linux-client/index.html) e o backend Rust.
 *
 * Expõe a mesma API `window.electronAPI` usada pela interface, mas troca o
 * IPC do Electron por um WebSocket local (127.0.0.1, mesma origem da pagina).
 */
(function () {
  if (window.electronAPI) return;

  const params = new URLSearchParams(window.location.search);
  const token = params.get('token') || '';
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const wsUrl = `${proto}//${window.location.host}/bridge?token=${encodeURIComponent(token)}`;

  const listeners = new Map();
  const cache = new Map();
  const pending = new Map();
  const queue = [];
  let ws = null;
  let nextId = 1;
  let reconnectTimer = null;

  function subscribe(channel, callback) {
    if (typeof callback !== 'function') return () => {};
    if (!listeners.has(channel)) listeners.set(channel, new Set());
    listeners.get(channel).add(callback);
    if (cache.has(channel)) {
      const args = cache.get(channel);
      try { callback(...args); } catch (_) {}
    }
    return () => {
      const set = listeners.get(channel);
      if (set) set.delete(callback);
    };
  }

  function emit(channel, ...args) {
    cache.set(channel, args);
    const set = listeners.get(channel);
    if (!set) return;
    for (const cb of Array.from(set)) {
      try { cb(...args); } catch (_) {}
    }
  }

  function emitMedia(type, payload) {
    const set = listeners.get('camcore:media');
    if (!set) return;
    for (const cb of Array.from(set)) {
      try { cb(type, payload); } catch (_) {}
    }
  }

  function postRaw(req) {
    if (ws && ws.readyState === WebSocket.OPEN) {
      try { ws.send(JSON.stringify(req)); return true; } catch (_) {}
    }
    return false;
  }

  function invoke(method, args) {
    const id = nextId++;
    const req = { id, method, params: args === undefined ? null : args };
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      if (!postRaw(req)) queue.push(req);
    });
  }

  function send(method, args) {
    const req = { method, params: args === undefined ? null : args };
    if (!postRaw(req)) queue.push(req);
  }

  function handleMessage(data) {
    let msg;
    try { msg = JSON.parse(data); } catch (_) { return; }
    if (!msg || typeof msg !== 'object') return;
    if (msg.event) {
      const args = Array.isArray(msg.args) ? msg.args : [];
      emit(msg.event, ...args);
      return;
    }
    if (msg.id !== undefined && msg.id !== null) {
      const entry = pending.get(msg.id);
      if (!entry) return;
      pending.delete(msg.id);
      if (msg.ok) entry.resolve(msg.result);
      else entry.reject(new Error(msg.error || 'Falha no backend Camcore'));
    }
  }

  function connect() {
    if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
    let socket;
    try { socket = new WebSocket(wsUrl); } catch (_) {
      reconnectTimer = setTimeout(connect, 500);
      return;
    }
    ws = socket;
    socket.binaryType = 'arraybuffer';

    socket.onopen = () => {
      if (ws !== socket) return;
      while (queue.length) {
        const req = queue.shift();
        try { socket.send(JSON.stringify(req)); } catch (_) {}
      }
    };

    socket.onmessage = (event) => {
      if (ws !== socket) return;
      if (event.data instanceof ArrayBuffer) {
        const view = new Uint8Array(event.data);
        // [tag=1 (evento de midia), tipo de midia, payload...]
        if (view.length >= 2 && view[0] === 1) {
          emitMedia(view[1], event.data.slice(2));
        }
        return;
      }
      if (typeof event.data === 'string') handleMessage(event.data);
    };

    socket.onclose = () => {
      if (ws === socket) ws = null;
      reconnectTimer = setTimeout(connect, 400);
    };

    socket.onerror = () => {
      try { socket.close(); } catch (_) {}
    };
  }

  connect();

  window.electronAPI = {
    platform: 'linux',

    getState: () => invoke('getState'),
    getLocalInfo: () => invoke('getLocalInfo'),

    connect: (target) => invoke('connect', { target }),
    connectManual: (value) => invoke('connectManual', { value }),
    disconnect: () => send('disconnect'),
    setAutoConnect: (value) => send('setAutoConnect', { value: !!value }),
    refresh: () => send('refresh'),
    setStreamAspect: (ratio) => send('setStreamAspect', { ratio }),
    control: (payload) => send('control', { payload }),

    enableVirtualCam: () => invoke('enableVirtualCam'),
    ackFrame: () => send('ackFrame'),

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

    openExternal: (url) => send('openExternal', { url }),
    openReadme: () => send('openReadme'),
    shutdownSession: () => send('shutdownSession'),
    closeApp: () => send('closeApp')
  };
})();
