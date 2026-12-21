'use strict';

/*
 * Camcore Client V1.13 - Android
 *
 * Implementa a mesma API `window.electronAPI` usada pela interface do cliente
 * Linux (linux-client/ui/index.html). A descoberta UDP e o ciclo de vida do
 * aplicativo ficam no lado nativo (AndroidCamcoreClientBridge); a conexão
 * WebSocket, o protocolo de mídia/controle e a reconexão ficam aqui em JS,
 * iguais ao comportamento de linux-client/main.js.
 */
(function () {
  const bridge = window.AndroidCamcoreClientBridge;
  if (!bridge) return;

  const APP_NAME = 'Camcore Client V1.13';
  const APP_VERSION = '1.13.0';
  const WS_PORT = 8765;
  const DISCOVERY_PORT = 8766;
  const PROTOCOL_VERSION = 2;
  const MEDIA_VIDEO = 1;
  const MEDIA_AUDIO = 2;
  const MEDIA_H264 = 3;
  const SETTINGS_KEY = 'camcore_android_settings';

  function noop() {}

  const listeners = new Map();
  function subscribe(channel, callback) {
    if (typeof callback !== 'function') return noop;
    if (!listeners.has(channel)) listeners.set(channel, new Set());
    listeners.get(channel).add(callback);
    return () => {
      const set = listeners.get(channel);
      if (set) set.delete(callback);
    };
  }
  function emit(channel, ...args) {
    const set = listeners.get(channel);
    if (!set) return;
    for (const cb of Array.from(set)) {
      try { cb(...args); } catch (_) {}
    }
  }

  let autoConnect = true;
  let lockedTarget = null;
  let userDisconnected = false;
  let active = null;
  let ws = null;
  let connecting = null;
  let reconnectTimer = null;
  let reconnectAttempts = 0;
  let quitting = false;
  let pendingVideo = 0;
  let statsTimer = null;
  let localInfo = { ips: [], wsPort: WS_PORT, discoveryPort: DISCOVERY_PORT, hostname: 'Android' };

  const devices = new Map();

  let status = {
    state: 'idle',
    text: 'Pronto',
    detail: 'Aguardando descoberta automática',
    transport: null,
    deviceName: null
  };

  const virtualCam = {
    available: false,
    running: false,
    device: '',
    message: 'Câmera virtual é um recurso exclusivo do cliente Linux'
  };

  const frameStats = {
    videoFrames: 0,
    audioChunks: 0,
    bytes: 0,
    audioBytes: 0,
    width: 0,
    height: 0,
    lastAt: Date.now()
  };

  /* ---------------------------------------------------------------- */
  /* Utilidades                                                       */
  /* ---------------------------------------------------------------- */

  function setStatus(state, text, detail = '', extra = {}) {
    status = {
      state,
      text,
      detail,
      transport: extra.transport !== undefined ? extra.transport : status.transport,
      deviceName: extra.deviceName !== undefined ? extra.deviceName : status.deviceName
    };
    emit('camcore:status', { ...status });
  }

  function normalizeIp(ip) {
    if (!ip) return '';
    const value = String(ip);
    if (value.startsWith('::ffff:')) return value.slice(7);
    return value;
  }

  function targetKey(target) {
    const host = target.ip.includes(':') ? `[${target.ip}]` : target.ip;
    return `${host}:${target.port || WS_PORT}`;
  }

  function targetUrl(target) {
    const host = target.ip.includes(':') ? `[${target.ip}]` : target.ip;
    return `ws://${host}:${target.port || WS_PORT}`;
  }

  function sameTarget(a, b) {
    if (!a || !b) return false;
    if (a.id && b.id && a.id === b.id) return true;
    if (a.name && b.name && a.name === b.name) return true;
    return targetKey(a) === targetKey(b);
  }

  function parseManualTarget(raw) {
    if (!raw) return null;
    let value = String(raw).trim();
    if (!value) return null;
    if (value.startsWith('ws://') || value.startsWith('wss://')) {
      try {
        const url = new URL(value);
        return {
          id: `manual:${url.hostname}:${url.port || WS_PORT}`,
          name: `IP ${url.hostname}`,
          ip: url.hostname.replace(/^\[|\]$/g, ''),
          port: Number(url.port) || WS_PORT,
          transport: 'manual'
        };
      } catch (_) {
        return null;
      }
    }

    let host = value;
    let port = WS_PORT;
    if (value.startsWith('[')) {
      const match = value.match(/^\[([^\]]+)\](?::(\d+))?$/);
      if (match) {
        host = match[1];
        port = Number(match[2]) || WS_PORT;
      }
    } else {
      const colonCount = (value.match(/:/g) || []).length;
      if (colonCount === 1) {
        const parts = value.split(':');
        host = parts[0];
        port = Number(parts[1]) || WS_PORT;
      } else if (colonCount === 0) {
        host = value;
      }
    }
    host = host.replace(/^\[|\]$/g, '');
    if (!host) return null;
    return {
      id: `manual:${host}:${port}`,
      name: `IP ${host}`,
      ip: host,
      port,
      transport: 'manual'
    };
  }

  function resolveTarget(target) {
    if (!target) return null;
    if (typeof target === 'string') {
      if (devices.has(target)) return devices.get(target);
      if (/^(wifi|usb|manual):/i.test(target)) {
        // Pode ser um alvo manual salvo anteriormente.
        const parsed = parseManualTarget(target.replace(/^manual:/i, ''));
        return parsed;
      }
      return parseManualTarget(target);
    }
    if (target.id && devices.has(target.id)) return devices.get(target.id);
    if (target.ip) {
      return {
        id: target.id || `manual:${target.ip}:${target.port || WS_PORT}`,
        name: target.name || target.ip,
        ip: target.ip,
        port: Number(target.port) || WS_PORT,
        transport: target.transport || 'manual'
      };
    }
    return null;
  }

  /* ---------------------------------------------------------------- */
  /* Persistência                                                     */
  /* ---------------------------------------------------------------- */

  function loadSettings() {
    try {
      const raw = localStorage.getItem(SETTINGS_KEY);
      if (!raw) return;
      const data = JSON.parse(raw);
      autoConnect = data.autoConnect !== false;
      if (data.lastTarget && data.lastTarget.ip) {
        // Mantém apenas como fallback; não conta como dispositivo descoberto.
        lockedTarget = { ...data.lastTarget, transport: data.lastTarget.transport || 'wifi' };
      }
    } catch (_) {}
  }

  function saveSettings() {
    try {
      const lastTarget = active
        ? {
            id: active.target.id,
            ip: active.target.ip,
            port: active.target.port,
            name: active.target.name,
            transport: active.target.transport
          }
        : lockedTarget;
      localStorage.setItem(SETTINGS_KEY, JSON.stringify({ autoConnect, lastTarget }));
    } catch (_) {}
  }

  /* ---------------------------------------------------------------- */
  /* Dispositivos (descoberta feita pelo lado nativo)                 */
  /* ---------------------------------------------------------------- */

  function broadcastDevices() {
    const list = Array.from(devices.values())
      .sort((a, b) => {
        const order = { usb: 0, wifi: 1, manual: 2 };
        return (order[a.transport] ?? 9) - (order[b.transport] ?? 9);
      })
      .map((d) => ({
        id: d.id,
        name: d.name,
        ip: d.ip,
        port: d.port || WS_PORT,
        transport: d.transport,
        serial: d.serial || null,
        lastSeen: d.lastSeen || Date.now(),
        version: d.version || null
      }));
    emit('camcore:devices', list);
  }

  window.camcoreNativeDevices = function (json) {
    let list;
    try {
      list = typeof json === 'string' ? JSON.parse(json) : json;
    } catch (_) {
      return;
    }
    if (!Array.isArray(list)) return;

    const now = Date.now();
    const received = new Set();
    for (const d of list) {
      if (!d || !d.ip) continue;
      const id = d.id || `wifi:${d.ip}:${d.port || WS_PORT}`;
      received.add(id);
      const existing = devices.get(id) || {};
      devices.set(id, {
        ...existing,
        ...d,
        ip: normalizeIp(d.ip),
        port: Number(d.port) || WS_PORT,
        id,
        transport: d.transport || 'wifi',
        lastSeen: d.lastSeen || now
      });
    }
    // Remove apenas dispositivos Wi-Fi que sumiram da descoberta.
    for (const [id, d] of devices) {
      if (d.transport === 'wifi' && !received.has(id)) devices.delete(id);
    }
    broadcastDevices();

    if (!active && !userDisconnected && autoConnect) {
      const manualIpLocked = lockedTarget && lockedTarget.transport === 'manual';
      if (manualIpLocked) {
        if (!connecting) maybeAutoConnect();
      } else if (!connecting) {
        maybeAutoConnect();
      } else {
        // Se a tentativa atual é um alvo salvo que não está mais na descoberta,
        // deixa o servidor recém-descoberto assumir.
        const staleAttempt = !Array.from(devices.values()).some((d) => sameTarget(connecting.target, d));
        if (staleAttempt) maybeAutoConnect();
      }
    }
  };

  window.camcoreNativeError = function (message) {
    if (message) setStatus('error', 'Erro de rede', String(message));
  };

  /* ---------------------------------------------------------------- */
  /* Conexão WebSocket com o servidor Android                         */
  /* ---------------------------------------------------------------- */

  function sendJson(obj) {
    if (!ws || ws.readyState !== WebSocket.OPEN) return false;
    try {
      ws.send(JSON.stringify(obj));
      return true;
    } catch (_) {
      return false;
    }
  }

  function sendControl(obj) {
    return sendJson({ type: 'control', ...obj });
  }

  function closeSocket(reason, options = {}) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
    if (ws) {
      const old = ws;
      ws = null;
      old.onopen = null;
      old.onerror = null;
      old.onclose = null;
      old.onmessage = null;
      try { old.close(); } catch (_) {}
    }
    if (connecting) {
      const c = connecting;
      connecting = null;
      try { c.socket.close(); } catch (_) {}
    }
    active = null;
    if (!options.silent) {
      setStatus('idle', reason || 'Desconectado', 'Aguardando conexão', { transport: null, deviceName: null });
      broadcastDevices();
    }
  }

  function connectToDevice(device, options = {}) {
    if (!device || !device.ip) return Promise.resolve({ ok: false, error: 'Endereço inválido' });
    const transport = device.transport || 'wifi';
    const normalized = {
      ...device,
      port: Number(device.port) || WS_PORT,
      transport
    };

    if (connecting && targetKey(connecting.target) === targetKey(normalized)) {
      return Promise.resolve({ ok: true, pending: true });
    }
    if (active && targetKey(active.target) === targetKey(normalized) && ws && ws.readyState === WebSocket.OPEN) {
      if (options.manual) {
        lockedTarget = { ...normalized };
        userDisconnected = false;
        active.target.transport = transport;
        active.target.name = normalized.name || active.target.name;
        active.deviceName = active.target.name;
        setStatus('connected', `Conectado a ${active.target.name || active.target.ip}`,
          `via ${String(transport).toUpperCase()}`,
          { transport, deviceName: active.target.name });
        saveSettings();
      }
      return Promise.resolve({ ok: true, already: true });
    }

    closeSocket(null, { silent: true });

    if (options.manual) {
      lockedTarget = { ...normalized };
      userDisconnected = false;
    }

    const url = targetUrl(normalized);
    setStatus('connecting', `Conectando a ${normalized.name || normalized.ip}...`, url, {
      transport,
      deviceName: normalized.name
    });

    let socket;
    try {
      socket = new WebSocket(url);
    } catch (err) {
      setStatus('error', 'Não foi possível conectar', err && err.message ? err.message : 'Falha de conexão', {
        transport,
        deviceName: normalized.name
      });
      scheduleReconnect(normalized);
      return Promise.resolve({ ok: false, error: err && err.message ? err.message : 'Falha de conexão' });
    }
    socket.binaryType = 'arraybuffer';
    connecting = { target: { ...normalized }, socket, startedAt: Date.now() };

    const handshakeTimer = setTimeout(() => {
      if (connecting && connecting.socket === socket) {
        try { socket.close(); } catch (_) {}
      }
    }, 9000);

    socket.onopen = () => {
      clearTimeout(handshakeTimer);
      if (connecting && connecting.socket === socket) connecting = null;
      ws = socket;
      reconnectAttempts = 0;
      lockedTarget = { ...normalized };
      active = {
        target: { ...normalized },
        connectedAt: Date.now(),
        deviceName: normalized.name,
        producerStatus: null
      };
      if (bridge.setDiscoveryTarget && normalized.ip && normalized.ip !== '127.0.0.1') {
        try { bridge.setDiscoveryTarget(normalized.ip); } catch (_) {}
      }
      setStatus('connected', `Conectado a ${normalized.name || normalized.ip}`,
        `via ${String(transport).toUpperCase()}`, {
          transport,
          deviceName: normalized.name
        });
      sendJson({
        type: 'consumer_hello',
        role: 'consumer',
        app: APP_NAME,
        version: APP_VERSION,
        protocol: PROTOCOL_VERSION,
        hostname: localInfo.hostname || 'Android',
        os: 'Android'
      });
      saveSettings();
      broadcastDevices();
    };

    socket.onmessage = (event) => {
      if (!active) return;
      const data = event.data;
      if (typeof data === 'string') {
        handleText(data);
      } else if (data && typeof data.byteLength === 'number') {
        if (data instanceof ArrayBuffer || Object.prototype.toString.call(data) === '[object ArrayBuffer]') {
          handleBinary(data);
        } else {
          handleBinary(data.buffer.slice(data.byteOffset || 0, (data.byteOffset || 0) + data.byteLength));
        }
      } else if (data && typeof data.arrayBuffer === 'function') {
        data.arrayBuffer().then(handleBinary).catch(() => {});
      }
    };

    socket.onerror = () => {
      clearTimeout(handshakeTimer);
      if (connecting && connecting.socket === socket) connecting = null;
      if (!active) {
        setStatus('error', 'Não foi possível conectar', 'Verifique se o Camcore Server está aberto e na mesma rede', {
          transport,
          deviceName: normalized.name
        });
        scheduleReconnect(normalized);
      }
    };

    socket.onclose = () => {
      clearTimeout(handshakeTimer);
      if (connecting && connecting.socket === socket) connecting = null;
      const wasActive = active && active.target && targetKey(active.target) === targetKey(normalized);
      if (wasActive) {
        ws = null;
        active = null;
        setStatus('idle', 'Conexão encerrada', 'Tentando reconectar...', {
          transport,
          deviceName: normalized.name
        });
        broadcastDevices();
        scheduleReconnect(normalized);
      }
    };

    return Promise.resolve({ ok: true, pending: true });
  }

  function scheduleReconnect(device) {
    if (quitting || !autoConnect || userDisconnected) return;
    clearTimeout(reconnectTimer);
    const target = lockedTarget || device;
    if (!target) return;
    reconnectAttempts = Math.min(reconnectAttempts + 1, 10);
    const delay = Math.min(1500 + reconnectAttempts * 500, 5000);
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      if (active || connecting || quitting || !autoConnect || userDisconnected) return;
      maybeAutoConnect();
      if (active || connecting) return;
      // Fallback para o último destino salvo quando a descoberta não responde.
      if (target && target.transport !== 'manual' && devices.size === 0) {
        connectToDevice(target, { manual: false });
      }
    }, delay);
  }

  function maybeAutoConnect() {
    if (!autoConnect || userDisconnected || active) return;
    const list = Array.from(devices.values()).filter((d) => d.transport === 'wifi');
    list.sort((a, b) => (b.lastSeen || 0) - (a.lastSeen || 0));
    if (lockedTarget && lockedTarget.transport === 'manual') {
      if (!connecting) connectToDevice(lockedTarget, { manual: false });
      return;
    }
    if (connecting) {
      // Não interrompe uma tentativa em andamento se o alvo ainda está disponível.
      const stillAvailable = list.some((d) => sameTarget(connecting.target, d));
      if (stillAvailable) return;
    }
    if (lockedTarget) {
      const preferred = list.find((d) => sameTarget(lockedTarget, d));
      if (preferred) {
        connectToDevice(preferred, { manual: false });
        return;
      }
    }
    // Qualquer servidor Camcore disponível na rede Wi-Fi é pareado automaticamente.
    if (list.length) connectToDevice(list[0], { manual: false });
  }

  function handleText(text) {
    let msg;
    try { msg = JSON.parse(text); } catch (_) { return; }
    if (!msg || typeof msg !== 'object') return;

    if (msg.type === 'shutdown_session') {
      emit('camcore:remote-shutdown');
      return;
    }

    if (msg.type === 'server_hello') {
      if (active) {
        active.target.name = msg.deviceName || msg.name || active.target.name;
        active.deviceName = active.target.name;
      }
      if (msg.producerConnected === false) {
        setStatus('connected', `Conectado a ${active ? active.target.name : 'Android'}`,
          'Aguardando a câmera do celular...', {
            transport: active ? active.target.transport : undefined,
            deviceName: active ? active.target.name : undefined
          });
      }
      broadcastDevices();
      return;
    }

    if (msg.type === 'producer_hello' || msg.type === 'status' || msg.type === 'producer_status') {
      if (active) {
        active.producerStatus = msg;
        // Um flip deixado por uma sessão anterior não deve fazer o novo
        // cliente iniciar espelhado; volta ao padrão (não espelhado) uma vez.
        if (!active.flipChecked) {
          active.flipChecked = true;
          if (msg.flipH || msg.flipV) {
            sendJson({ type: 'control', action: 'flip_h', value: false });
            sendJson({ type: 'control', action: 'flip_v', value: false });
          }
        }
      }
      if (msg.width > 0 && msg.height > 0) {
        frameStats.width = msg.width;
        frameStats.height = msg.height;
      }
      const cameraReady = msg.cameraReady !== false;
      const label = msg.deviceName || (active && active.target ? active.target.name : 'Android');
      if (msg.type === 'producer_hello') {
        if (active) {
          active.target.name = msg.deviceName || active.target.name;
          active.deviceName = active.target.name;
        }
        broadcastDevices();
      }
      if (active) {
        const transport = active.target.transport;
        const res = msg.resolution ? ` • ${String(msg.resolution).toUpperCase()}` : '';
        const fps = msg.fps ? ` • ${msg.fps} fps` : '';
        if (cameraReady) {
          setStatus('connected', `Transmitindo de ${label}${res}${fps}`,
            `via ${String(transport).toUpperCase()}`, { transport, deviceName: label });
        } else {
          setStatus('connected', `Conectado a ${label}`,
            msg.cameraError || 'Aguardando permissão da câmera...', { transport, deviceName: label });
        }
      }
      emit('camcore:producer-status', msg);
      return;
    }

    if (msg.type === 'pong') return;
    if (msg.type === 'error') {
      setStatus('error', 'Erro no servidor Android', msg.message || 'Erro desconhecido');
    }
  }

  /* ---------------------------------------------------------------- */
  /* Mídia                                                            */
  /* ---------------------------------------------------------------- */

  function jpegSize(bytes) {
    if (!bytes || bytes.length < 4) return null;
    if (bytes[0] !== 0xff || bytes[1] !== 0xd8) return null;
    let i = 2;
    while (i + 9 < bytes.length) {
      if (bytes[i] !== 0xff) { i++; continue; }
      const marker = bytes[i + 1];
      if (marker === 0xd8 || marker === 0xd9) { i += 2; continue; }
      if (i + 3 >= bytes.length) break;
      const length = (bytes[i + 2] << 8) | bytes[i + 3];
      if (length < 2) break;
      if (marker >= 0xc0 && marker <= 0xc3) {
        return {
          height: (bytes[i + 5] << 8) | bytes[i + 6],
          width: (bytes[i + 7] << 8) | bytes[i + 8]
        };
      }
      i += 2 + length;
    }
    return null;
  }

  function handleBinary(buffer) {
    const bytes = new Uint8Array(buffer);
    if (bytes.length < 2) return;
    const type = bytes[0];
    const payload = bytes.slice(1);

    if (type === MEDIA_VIDEO) {
      frameStats.videoFrames++;
      frameStats.bytes += payload.length;
      const size = jpegSize(payload);
      if (size && size.width && size.height) {
        frameStats.width = size.width;
        frameStats.height = size.height;
      }
      if (pendingVideo < 4) {
        pendingVideo++;
        emit('camcore:media', MEDIA_VIDEO, payload);
      }
    } else if (type === MEDIA_H264) {
      // Servidor Android V1.12: access unit H.264 Annex-B. Não descartar
      // P-frames aqui; o decoder re-sincroniza em keyframes e controla a fila.
      frameStats.videoFrames++;
      frameStats.bytes += payload.length;
      if (active) active.codec = 'h264';
      emit('camcore:media', MEDIA_H264, payload);
    } else if (type === MEDIA_AUDIO) {
      frameStats.audioChunks++;
      frameStats.audioBytes += payload.length;
      frameStats.bytes += payload.length;
      emit('camcore:media', MEDIA_AUDIO, payload);
    }
  }

  function startStats() {
    if (statsTimer) return;
    statsTimer = setInterval(() => {
      const now = Date.now();
      const elapsed = Math.max(0.001, (now - frameStats.lastAt) / 1000);
      const stats = {
        fps: Math.round((frameStats.videoFrames / elapsed) * 10) / 10,
        kbps: Math.round((frameStats.bytes * 8) / elapsed / 1000),
        audioKbps: Math.round((frameStats.audioBytes * 8) / elapsed / 1000),
        width: frameStats.width,
        height: frameStats.height,
        videoEnabled: !!active
      };
      emit('camcore:stats', stats);
      frameStats.videoFrames = 0;
      frameStats.audioChunks = 0;
      frameStats.bytes = 0;
      frameStats.audioBytes = 0;
      frameStats.lastAt = now;
    }, 1000);
  }

  /* ---------------------------------------------------------------- */
  /* Estado para a interface                                          */
  /* ---------------------------------------------------------------- */

  function refreshLocalInfo() {
    try {
      if (bridge.getLocalInfo) {
        const parsed = JSON.parse(bridge.getLocalInfo());
        if (parsed && typeof parsed === 'object') localInfo = { ...localInfo, ...parsed };
      }
    } catch (_) {}
    return localInfo;
  }

  function getState() {
    return {
      platform: 'linux',
      version: APP_VERSION,
      wsPort: WS_PORT,
      discoveryPort: DISCOVERY_PORT,
      status: { ...status },
      devices: Array.from(devices.values()).map((d) => ({ ...d })),
      active: active
        ? {
            name: active.target.name,
            ip: active.target.ip,
            port: active.target.port,
            transport: active.target.transport,
            connectedAt: active.connectedAt,
            producerStatus: active.producerStatus
          }
        : null,
      virtualCam: { ...virtualCam },
      autoConnect,
      localIps: localInfo.ips || [],
      adbAvailable: false,
      adbDevices: []
    };
  }

  /* ---------------------------------------------------------------- */
  /* API exposta para a interface (mesmo contrato do preload.js)      */
  /* ---------------------------------------------------------------- */

  window.electronAPI = {
    platform: 'linux',

    getState: () => Promise.resolve(getState()),
    getLocalInfo: () => Promise.resolve(refreshLocalInfo()),

    connect: (target) => {
      const resolved = resolveTarget(target);
      if (!resolved) return Promise.resolve({ ok: false, error: 'Endereço inválido' });
      userDisconnected = false;
      return connectToDevice(resolved, { manual: true }).then((res) => ({ ...res, target: resolved }));
    },
    connectManual: (value) => {
      const target = parseManualTarget(value);
      if (!target) return Promise.resolve({ ok: false, error: 'Informe um IPv4, IPv6 ou endereço ws:// válido.' });
      userDisconnected = false;
      return connectToDevice(target, { manual: true }).then((res) => ({ ...res, target }));
    },
    disconnect: () => {
      userDisconnected = true;
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
      lockedTarget = null;
      saveSettings();
      closeSocket('Desconectado pelo usuário');
    },
    setAutoConnect: (value) => {
      autoConnect = !!value;
      userDisconnected = false;
      if (autoConnect) lockedTarget = null;
      saveSettings();
      emit('camcore:auto', autoConnect);
      if (autoConnect) maybeAutoConnect();
    },
    refresh: () => {
      if (bridge.refreshDiscovery) {
        try { bridge.refreshDiscovery(); } catch (_) {}
      }
      refreshLocalInfo();
      broadcastDevices();
    },
    setStreamAspect: () => {},
    control: (payload) => {
      if (!payload || typeof payload !== 'object') return;
      sendControl(payload);
    },
    enableVirtualCam: () => Promise.resolve({ ok: false, ...virtualCam }),
    ackFrame: () => { pendingVideo = Math.max(0, pendingVideo - 1); },

    onMedia: (cb) => subscribe('camcore:media', cb),
    onStatus: (cb) => subscribe('camcore:status', cb),
    onDevices: (cb) => subscribe('camcore:devices', cb),
    onStats: (cb) => subscribe('camcore:stats', cb),
    onVirtualCam: (cb) => subscribe('camcore:virtualcam', cb),
    onProducerStatus: (cb) => subscribe('camcore:producer-status', cb),
    onActive: (cb) => subscribe('camcore:active', cb),
    onAuto: (cb) => subscribe('camcore:auto', cb),
    onRemoteShutdown: (cb) => subscribe('camcore:remote-shutdown', cb),

    openExternal: (url) => {
      if (typeof url === 'string' && /^https?:\/\//i.test(url) && bridge.openExternal) {
        try { bridge.openExternal(url); } catch (_) {}
      }
    },
    openReadme: () => {
      if (bridge.openExternal) {
        try { bridge.openExternal('https://github.com/Solmus/Camcore-Suite#readme'); } catch (_) {}
      }
    },
    shutdownSession: () => {
      sendJson({ type: 'shutdown_session' });
    },
    closeApp: () => {
      quitting = true;
      cleanup();
      if (bridge.closeApp) {
        try { bridge.closeApp(); } catch (_) {}
      }
    }
  };

  function cleanup() {
    clearTimeout(reconnectTimer);
    clearInterval(statsTimer);
    reconnectTimer = null;
    statsTimer = null;
    closeSocket(null, { silent: true });
  }

  /* ---------------------------------------------------------------- */
  /* Inicialização                                                    */
  /* ---------------------------------------------------------------- */

  loadSettings();
  refreshLocalInfo();
  startStats();

  if (bridge.startDiscovery) {
    try { bridge.startDiscovery(); } catch (_) {}
  }
  if (lockedTarget) {
    devices.set(lockedTarget.id, { ...lockedTarget, lastSeen: Date.now() });
    if (bridge.setDiscoveryTarget) {
      try { bridge.setDiscoveryTarget(lockedTarget.ip); } catch (_) {}
    }
  }
  emit('camcore:devices', Array.from(devices.values()));
  emit('camcore:virtualcam', { ...virtualCam });
  emit('camcore:status', { ...status });

  // Tenta conectar imediatamente ao último alvo salvo (igual ao main.js).
  // Assim que abre: pareia automaticamente com o servidor descoberto.
  setTimeout(() => {
    if (!autoConnect || userDisconnected || active || connecting) return;
    maybeAutoConnect();
  }, 800);
  // Fallback para o último destino salvo se a descoberta UDP estiver bloqueada.
  setTimeout(() => {
    if (!autoConnect || userDisconnected || active || connecting) return;
    if (!lockedTarget || lockedTarget.transport === 'manual') return;
    if (devices.size > 0) return;
    connectToDevice(lockedTarget, { manual: false });
  }, 4500);
})();
