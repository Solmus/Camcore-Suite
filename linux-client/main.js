'use strict';

const { app, BrowserWindow, ipcMain, shell, nativeImage, Menu } = require('electron');
const path = require('path');
const os = require('os');
const fs = require('fs');
const dgram = require('dgram');
const net = require('net');
const { execFile, execFileSync } = require('child_process');
const { spawn } = require('child_process');
const WebSocket = require('ws');
const pkg = require('./package.json');

const APP_NAME = 'Camcore Client V1.13';
const WS_PORT = Number(process.env.CAMCORE_WS_PORT || 8765);
const DISCOVERY_PORT = Number(process.env.CAMCORE_DISCOVERY_PORT || 8766);
const VIRTUAL_DEVICE = process.env.CAMCORE_V4L2_DEVICE || '/dev/video10';
const PROTOCOL_VERSION = 2;
const MEDIA_VIDEO = 1;
const MEDIA_AUDIO = 2;
const MEDIA_H264 = 3;

let mainWindow = null;
let quitting = false;
let ws = null;
let wsHeartbeat = null;
let wsLastPong = 0;
let connecting = null;
let active = null;
let reconnectTimer = null;
let reconnectAttempts = 0;
let lockedTarget = null;
let autoConnect = true;
let userDisconnected = false;
let manualSelection = false;
let currentStreamAspect = 16 / 9;
let lastOrientation = 'landscape';

let udpSocket = null;
let discoveryTimer = null;
let deviceSweepTimer = null;
let adbTimer = null;
let adbBusy = false;
let adbAvailable = null;
let adbLaunches = new Map();
let adbPorts = new Map();

let ffmpeg = null;
let ffmpegRestartAt = 0;
let ffmpegStderr = '';
let ffmpegKind = null;
let lastVideoSize = null;
let virtualCam = {
  available: false,
  running: false,
  device: VIRTUAL_DEVICE,
  message: 'Verificando câmera virtual...',
  input: null,
  width: 0,
  height: 0,
  targetWidth: 0,
  targetHeight: 0,
  synced: false
};
// Preview leve (H.264 -> MJPEG) apenas para a janela do cliente.
let previewFfmpeg = null;
let previewRestartAt = 0;
let previewBuffer = Buffer.alloc(0);
let previewSynced = false;
const H264_START_CODE = Buffer.from([0x00, 0x00, 0x01]);

let frameStats = {
  videoFrames: 0,
  audioChunks: 0,
  bytes: 0,
  audioBytes: 0,
  fps: 0,
  kbps: 0,
  fpsPeak: 0,
  width: 0,
  height: 0,
  lastAt: Date.now()
};
let pendingVideo = 0;
let statsTimer = null;

const devices = new Map();

let status = {
  state: 'idle',
  text: 'Pronto',
  detail: 'Aguardando descoberta automática',
  transport: null,
  deviceName: null
};

/* ------------------------------------------------------------------ */
/* Utilidades                                                          */
/* ------------------------------------------------------------------ */

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function execFileAsync(file, args, options = {}) {
  return new Promise((resolve, reject) => {
    execFile(file, args, { timeout: 8000, ...options }, (error, stdout, stderr) => {
      if (error) {
        error.stdout = stdout;
        error.stderr = stderr;
        reject(error);
        return;
      }
      resolve({ stdout: stdout || '', stderr: stderr || '' });
    });
  });
}

function broadcast(channel, ...args) {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  const wc = mainWindow.webContents;
  if (!wc || wc.isDestroyed()) return;
  try {
    wc.send(channel, ...args);
  } catch (_) {}
}

function setStatus(state, text, detail = '', extra = {}) {
  status = {
    state,
    text,
    detail,
    transport: extra.transport !== undefined ? extra.transport : status.transport,
    deviceName: extra.deviceName !== undefined ? extra.deviceName : status.deviceName
  };
  broadcast('camcore:status', status);
}

function normalizeIp(ip) {
  if (!ip) return '';
  if (ip.startsWith('::ffff:')) return ip.slice(7);
  return ip;
}

function localAddresses() {
  const result = [];
  const interfaces = os.networkInterfaces();
  for (const [name, addrs] of Object.entries(interfaces)) {
    for (const addr of addrs || []) {
      if (addr.internal) continue;
      result.push({ name, address: normalizeIp(addr.address), family: addr.family, netmask: addr.netmask });
    }
  }
  return result;
}

function ipv4ToInt(ip) {
  const parts = ip.split('.').map((n) => parseInt(n, 10));
  if (parts.length !== 4 || parts.some((n) => !Number.isFinite(n))) return 0;
  return (((parts[0] << 24) >>> 0) + (parts[1] << 16) + (parts[2] << 8) + parts[3]) >>> 0;
}

function intToIpv4(int) {
  return [int >>> 24, (int >>> 16) & 255, (int >>> 8) & 255, int & 255].join('.');
}

function broadcastAddresses() {
  const targets = new Set(['255.255.255.255']);
  for (const addr of localAddresses()) {
    if (addr.family !== 'IPv4' || !addr.netmask) continue;
    const ipInt = ipv4ToInt(addr.address);
    const maskInt = ipv4ToInt(addr.netmask);
    if (!ipInt || !maskInt) continue;
    targets.add(intToIpv4(((ipInt & maskInt) | (~maskInt >>> 0)) >>> 0));
    targets.add(addr.address);
  }
  // Faixas comuns de tethering USB / hotspot Android.
  ['192.168.42.129', '192.168.42.1', '192.168.43.1', '192.168.137.1', '10.42.0.1'].forEach((ip) => targets.add(ip));
  return Array.from(targets);
}

function targetUrl(target) {
  const host = target.ip.includes(':') ? `[${target.ip}]` : target.ip;
  return `ws://${host}:${target.port || WS_PORT}`;
}

function targetKey(target) {
  return `${target.ip}:${target.port || WS_PORT}`;
}

// Compara destinos de forma tolerante: se o celular mudou de IP (DHCP),
// o id estável do dispositivo ou o nome ainda identificam a mesma máquina.
function sameTarget(a, b) {
  if (!a || !b) return false;
  if (a.id && b.id && a.id === b.id) return true;
  if (a.name && b.name && a.name === b.name) return true;
  return targetKey(a) === targetKey(b);
}

function hasUsbDevice() {
  const now = Date.now();
  for (const device of devices.values()) {
    if (device.transport === 'usb' && now - (device.lastSeen || 0) < 15000) return true;
  }
  return false;
}

/* ------------------------------------------------------------------ */
/* Persistência de configuração                                        */
/* ------------------------------------------------------------------ */

function settingsFile() {
  return path.join(app.getPath('userData'), 'camcore-settings.json');
}

function loadSettings() {
  try {
    const raw = fs.readFileSync(settingsFile(), 'utf8');
    const data = JSON.parse(raw);
    autoConnect = data.autoConnect !== false;
    if (data.lastTarget && data.lastTarget.ip) {
      // Apenas guarda o último destino como fallback; não o trata como
      // descoberto, para não atrasar/bloquear o pareamento com um novo
      // celular disponível via USB ou Wi-Fi.
      lockedTarget = { ...data.lastTarget, transport: data.lastTarget.transport || 'wifi' };
    }
  } catch (_) {}
}

function saveSettings() {
  try {
    fs.mkdirSync(path.dirname(settingsFile()), { recursive: true });
    fs.writeFileSync(
      settingsFile(),
      JSON.stringify(
        {
          autoConnect,
          lastTarget: active
            ? {
                id: active.target.id,
                ip: active.target.ip,
                port: active.target.port,
                name: active.target.name,
                transport: active.target.transport
              }
            : lockedTarget
        },
        null,
        2
      )
    );
  } catch (_) {}
}

/* ------------------------------------------------------------------ */
/* Descoberta UDP                                                      */
/* ------------------------------------------------------------------ */

function startDiscovery() {
  if (udpSocket) return;
  udpSocket = dgram.createSocket({ type: 'udp4', reuseAddr: true });
  udpSocket.on('error', (err) => {
    console.error('[Camcore discovery]', err.message);
    try { udpSocket.close(); } catch (_) {}
    udpSocket = null;
    setTimeout(startDiscovery, 3000);
  });
  udpSocket.on('message', (data, rinfo) => {
    let msg;
    try { msg = JSON.parse(data.toString('utf8')); } catch (_) { return; }
    if (!msg || msg.magic !== 'camcore') return;
    if (msg.type !== 'offer') return;

    const ip = normalizeIp(msg.ip || rinfo.address);
    if (!ip) return;
    const port = Number(msg.port) || WS_PORT;
    const device = {
      id: msg.deviceId ? `wifi:${msg.deviceId}` : `wifi:${ip}:${port}`,
      name: msg.name || `Android (${ip})`,
      ip,
      port,
      transport: 'wifi',
      version: msg.version || null,
      lastSeen: Date.now()
    };
    touchDevice(device);
    broadcastDevices();
    if (!active && !userDisconnected && autoConnect) {
      const manualIpLocked = lockedTarget && lockedTarget.transport === 'manual';
      if (manualIpLocked) {
        if (!connecting && sameTarget(lockedTarget, device)) connectToDevice(device);
      } else if (!manualSelection || (lockedTarget && sameTarget(lockedTarget, device))) {
        // USB tem prioridade quando o cabo está conectado. Uma tentativa de
        // conexão a um alvo salvo que não está mais sendo descoberto pode ser
        // substituída pelo servidor que acabou de responder.
        if (!hasUsbDevice()) {
          const staleAttempt = connecting && !sameTarget(connecting.target, device) &&
            !devices.has(connecting.target.id);
          if (!connecting || staleAttempt) connectToDevice(device);
        }
      }
    }
  });
  udpSocket.bind(0, () => {
    try { udpSocket.setBroadcast(true); } catch (_) {}
    if (!discoveryTimer) {
      discoveryTimer = setInterval(sendDiscovery, 2000);
      sendDiscovery();
    }
  });
  if (!deviceSweepTimer) {
    deviceSweepTimer = setInterval(() => {
      const now = Date.now();
      let changed = false;
      for (const [id, device] of devices) {
        if (device.transport === 'wifi' && now - device.lastSeen > 15000) {
          devices.delete(id);
          changed = true;
        }
      }
      if (changed) broadcastDevices();
      updateVirtualCamAvailability();
    }, 5000);
  }
}

function sendDiscovery() {
  if (!udpSocket) return;
  const message = Buffer.from(
    JSON.stringify({
      magic: 'camcore',
      type: 'discover',
      version: PROTOCOL_VERSION,
      host: os.hostname(),
      port: WS_PORT
    })
  );
  const targets = new Set(broadcastAddresses());
  if (lockedTarget && lockedTarget.ip) targets.add(lockedTarget.ip);
  for (const device of devices.values()) {
    if (device.transport === 'wifi') targets.add(device.ip);
  }
  for (const ip of targets) {
    try {
      udpSocket.send(message, 0, message.length, DISCOVERY_PORT, ip, () => {});
    } catch (_) {}
  }
}

function touchDevice(device) {
  const existing = devices.get(device.id);
  const merged = {
    ...(existing || {}),
    ...device,
    lastSeen: Date.now()
  };
  devices.set(device.id, merged);
  return merged;
}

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
      port: d.port,
      transport: d.transport,
      serial: d.serial || null,
      lastSeen: d.lastSeen,
      version: d.version || null
    }));
  broadcast('camcore:devices', list);
}

/* ------------------------------------------------------------------ */
/* USB / ADB                                                           */
/* ------------------------------------------------------------------ */

function startAdbWatcher() {
  if (adbTimer) return;
  adbTimer = setInterval(updateAdb, 3000);
  updateAdb();
}

async function updateAdb() {
  if (adbBusy || quitting) return;
  adbBusy = true;
  try {
    let result;
    try {
      result = await execFileAsync('adb', ['devices', '-l'], { timeout: 5000 });
      adbAvailable = true;
    } catch (err) {
      if (err.code === 'ENOENT') {
        adbAvailable = false;
        return;
      }
      adbAvailable = true;
      return;
    }

    const seen = new Set();
    const lines = result.stdout.split(/\r?\n/);
    for (const line of lines) {
      const match = line.match(/^([^\s]+)\s+(device|unauthorized|offline)\b(.*)$/);
      if (!match) continue;
      const serial = match[1];
      const adbState = match[2];
      if (adbState !== 'device') {
        if (adbState === 'unauthorized' && !active && !connecting) {
          setStatus('error', 'USB: autorize a depuração no celular', 'Aceite o aviso "Permitir depuração USB" na tela do Android.');
        }
        continue;
      }
      seen.add(serial);

      const modelMatch = match[3].match(/model:([^\s]+)/);
      const model = (modelMatch ? modelMatch[1] : serial).replace(/_/g, ' ');

      let localPort = adbPorts.get(serial);
      if (!localPort) {
        localPort = 18765 + adbPorts.size;
        adbPorts.set(serial, localPort);
      }
      try {
        await execFileAsync('adb', ['-s', serial, 'forward', `tcp:${localPort}`, `tcp:${WS_PORT}`], { timeout: 6000 });
      } catch (err) {
        adbPorts.delete(serial);
        continue;
      }

      const device = touchDevice({
        id: `usb:${serial}`,
        name: `${model} (USB)`,
        ip: '127.0.0.1',
        port: localPort,
        transport: 'usb',
        serial,
        version: null
      });

      if (autoConnect && !userDisconnected) {
        // USB tem prioridade: cabo conectado deve assumir o streaming sozinho,
        // exceto quando o usuário escolheu explicitamente outro destino.
        const manualIpLocked = lockedTarget && lockedTarget.transport === 'manual';
        if (!manualIpLocked && !manualSelection) {
          launchAndroidApp(serial);
          const usbAlreadyActive = active && active.target.transport === 'usb' && active.target.serial === serial;
          const usbConnecting = connecting && connecting.target.transport === 'usb' && connecting.target.serial === serial;
          if (!usbAlreadyActive && !usbConnecting) {
            // Substitui inclusive uma tentativa Wi-Fi ainda em andamento.
            if (!active || active.target.transport !== 'usb') {
              connectToDevice(device, { manual: false, usb: true });
            }
          }
        }
      }
    }

    // Remove dispositivos USB desconectados.
    for (const [id, device] of devices) {
      if (device.transport !== 'usb') continue;
      if (seen.has(device.serial)) continue;
      devices.delete(id);
      if (active && active.target.serial === device.serial) {
        closeSocket('Dispositivo USB desconectado');
      }
      const port = adbPorts.get(device.serial);
      if (port) {
        adbPorts.delete(device.serial);
        execFileAsync('adb', ['-s', device.serial, 'forward', '--remove', `tcp:${port}`]).catch(() => {});
      }
    }
    broadcastDevices();
  } finally {
    adbBusy = false;
  }
}

async function launchAndroidApp(serial) {
  if (!serial) return;
  const now = Date.now();
  const last = adbLaunches.get(serial) || 0;
  if (now - last < 20000) return;
  adbLaunches.set(serial, now);
  try {
    await execFileAsync('adb', ['-s', serial, 'shell', 'am', 'start', '-n', 'com.camcore.suite/.MainActivity'], { timeout: 8000 });
    setStatus('connecting', 'Abrindo o Camcore no celular...', 'O aplicativo está sendo iniciado via USB.');
  } catch (_) {}
}

async function removeAllForwards() {
  for (const [serial, port] of adbPorts) {
    try {
      await execFileAsync('adb', ['-s', serial, 'forward', '--remove', `tcp:${port}`], { timeout: 3000 });
    } catch (_) {}
  }
  adbPorts.clear();
}

/* ------------------------------------------------------------------ */
/* Conexão WebSocket com o servidor Android                            */
/* ------------------------------------------------------------------ */

function connectToDevice(device, options = {}) {
  if (!device || !device.ip) return Promise.resolve({ ok: false, error: 'Endereço inválido' });
  if (connecting && targetKey(connecting.target) === targetKey(device)) {
    return Promise.resolve({ ok: true, pending: true });
  }
  if (active && targetKey(active.target) === targetKey(device) && ws && ws.readyState === WebSocket.OPEN) {
    if (options.manual) {
      lockedTarget = { ...device };
      userDisconnected = false;
      active.target.transport = device.transport;
      active.target.name = device.name || active.target.name;
      active.deviceName = active.target.name;
      setStatus('connected', `Conectado a ${active.target.name || active.target.ip}`,
        `via ${String(device.transport || 'manual').toUpperCase()}`,
        { transport: device.transport, deviceName: active.target.name });
      saveSettings();
    }
    return Promise.resolve({ ok: true, already: true });
  }

  clearTimeout(reconnectTimer);
  reconnectTimer = null;
  closeSocket(null, { silent: true });

  if (options.manual) {
    lockedTarget = { ...device };
    userDisconnected = false;
  } else if (!lockedTarget) {
    lockedTarget = null;
  }

  const url = targetUrl(device);
  setStatus('connecting', `Conectando a ${device.name || device.ip}...`, url, {
    transport: device.transport,
    deviceName: device.name
  });

  const socket = new WebSocket(url, {
    handshakeTimeout: 7000,
    perMessageDeflate: false,
    maxPayload: 32 * 1024 * 1024
  });
  connecting = { target: { ...device }, socket, startedAt: Date.now() };

  const handshakeTimer = setTimeout(() => {
    if (connecting && connecting.socket === socket) {
      try { socket.terminate(); } catch (_) {}
    }
  }, 9000);

  socket.on('open', () => {
    clearTimeout(handshakeTimer);
    if (connecting && connecting.socket === socket) connecting = null;
    ws = socket;
    wsLastPong = Date.now();
    reconnectAttempts = 0;
    // Mantém a reconexão no mesmo destino/transporte que realmente conectou.
    lockedTarget = { ...device };
    lastVideoSize = null;
    active = {
      target: { ...device },
      connectedAt: Date.now(),
      deviceName: device.name,
      producerStatus: null,
      codec: null
    };
    setStatus('connected', `Conectado a ${device.name || device.ip}`, `via ${device.transport.toUpperCase()}`, {
      transport: device.transport,
      deviceName: device.name
    });
    sendJson({
      type: 'consumer_hello',
      role: 'consumer',
      app: APP_NAME,
      version: pkg.version,
      protocol: PROTOCOL_VERSION,
      hostname: os.hostname(),
      os: `${os.type()} ${os.release()}`
    });
    saveSettings();
    broadcastDevices();

    clearInterval(wsHeartbeat);
    wsHeartbeat = setInterval(() => {
      if (!ws || ws.readyState !== WebSocket.OPEN) return;
      if (Date.now() - wsLastPong > 20000) {
        try { ws.terminate(); } catch (_) {}
        return;
      }
      try { ws.ping(); } catch (_) {}
    }, 5000);
  });

  socket.on('pong', () => {
    wsLastPong = Date.now();
  });

  socket.on('message', (data, isBinary) => {
    if (!active) return;
    if (isBinary) {
      handleBinary(data);
    } else {
      handleText(data.toString('utf8'));
    }
  });

  socket.on('error', (err) => {
    clearTimeout(handshakeTimer);
    const message = err && err.message ? err.message : 'Falha de conexão';
    if (connecting && connecting.socket === socket) connecting = null;
    if (!active) {
      setStatus('error', 'Não foi possível conectar', message, {
        transport: device.transport,
        deviceName: device.name
      });
      if (device.transport === 'usb' && device.serial) {
        launchAndroidApp(device.serial);
      }
      scheduleReconnect(device);
    }
  });

  socket.on('close', () => {
    clearTimeout(handshakeTimer);
    if (connecting && connecting.socket === socket) connecting = null;
    const wasActive = active && active.target && targetKey(active.target) === targetKey(device);
    if (wasActive) {
      clearInterval(wsHeartbeat);
      wsHeartbeat = null;
      ws = null;
      active = null;
      stopVirtualCam();
      setStatus('idle', 'Conexão encerrada', 'Tentando reconectar...', {
        transport: device.transport,
        deviceName: device.name
      });
      broadcastDevices();
      scheduleReconnect(device);
    }
  });

  socket.on('unexpected-response', (_req, res) => {
    setStatus('error', 'Servidor recusou a conexão', `HTTP ${res.statusCode}`);
  });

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
    // Fallback: destino salvo ainda não descoberto (ex.: UDP bloqueado).
    if (target && target.transport !== 'manual' && devices.size === 0) {
      if (target.transport === 'usb') {
        if (target.serial) launchAndroidApp(target.serial);
        connectToDevice(target, { manual: false, usb: true });
      } else {
        connectToDevice(target, { manual: false });
      }
    }
  }, delay);
}

function maybeAutoConnect() {
  if (!autoConnect || userDisconnected || active || connecting) return;
  const list = Array.from(devices.values());
  const usb = list.find((d) => d.transport === 'usb');
  if (usb) {
    connectToDevice(usb, { usb: true });
    return;
  }
  // IP manual tem prioridade sobre descoberta automática.
  if (lockedTarget && lockedTarget.transport === 'manual') {
    connectToDevice(lockedTarget, { manual: false });
    return;
  }
  if (lockedTarget) {
    const preferred = list.find((d) => d.transport === 'wifi' && sameTarget(lockedTarget, d));
    if (preferred) {
      connectToDevice(preferred);
      return;
    }
  }
  // Qualquer servidor Camcore disponível na rede Wi-Fi é identificado e pareado.
  const wifi = list
    .filter((d) => d.transport === 'wifi')
    .sort((a, b) => b.lastSeen - a.lastSeen)[0];
  if (wifi) connectToDevice(wifi);
}

function closeSocket(reason, options = {}) {
  clearTimeout(reconnectTimer);
  reconnectTimer = null;
  clearInterval(wsHeartbeat);
  wsHeartbeat = null;
  if (ws) {
    try { ws.removeAllListeners(); ws.close(); } catch (_) {}
    ws = null;
  }
  if (connecting) {
    try { connecting.socket.terminate(); } catch (_) {}
    connecting = null;
  }
  active = null;
  stopVirtualCam();
  if (!options.silent) {
    setStatus('idle', reason || 'Desconectado', 'Aguardando conexão', { transport: null, deviceName: null });
    broadcastDevices();
  }
}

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

function handleText(text) {
  let msg;
  try { msg = JSON.parse(text); } catch (_) { return; }
  if (!msg || typeof msg !== 'object') return;

  if (msg.type === 'shutdown_session') {
    broadcast('camcore:remote-shutdown');
    quitting = true;
    cleanup();
    app.quit();
    return;
  }

  if (msg.type === 'server_hello') {
    if (active) {
      active.target.name = msg.deviceName || msg.name || active.target.name;
      active.deviceName = active.target.name;
    }
    if (msg.producerConnected === false) {
      setStatus('connected', `Conectado a ${active?.target?.name || 'Android'}`, 'Aguardando a câmera do celular...', {
        transport: active?.target?.transport,
        deviceName: active?.target?.name
      });
    }
    broadcastDevices();
    return;
  }

  if (msg.type === 'producer_hello' || msg.type === 'status' || msg.type === 'producer_status') {
    if (active) active.producerStatus = msg;
    const cameraReady = msg.cameraReady !== false;
    const label = msg.deviceName || active?.target?.name || 'Android';
    if (msg.type === 'producer_hello') {
      if (active) {
        active.target.name = msg.deviceName || active.target.name;
        active.deviceName = active.target.name;
      }
      broadcastDevices();
    }
    if (active) {
      if (msg.codec) active.codec = msg.codec;
      if (msg.width > 0 && msg.height > 0) {
        const width = Number(msg.width);
        const height = Number(msg.height);
        const rotation = Number(msg.rotation) || 0;
        const ratio = width / height;
        const previous = active.streamLayout || null;
        const sizeChanged = !previous ||
          previous.width !== width ||
          previous.height !== height;
        const orientationChanged = sizeChanged || previous.rotation !== rotation;
        lastVideoSize = { width, height };
        frameStats.width = width;
        frameStats.height = height;
        active.streamLayout = {
          width,
          height,
          rotation,
          orientation: ratio >= 1 ? 'landscape' : 'portrait'
        };
        if (sizeChanged) {
          // O servidor já envia os quadros na orientação atual da câmera
          // (retrato ou paisagem, incluindo +90°/-90°). Apenas seguimos o
          // tamanho anunciado para manter a janela e o preview sem cortes
          // nem esticamento.
          maybeAdaptWindowToStreamAspect(ratio);
        }
        if (orientationChanged) {
          broadcast('camcore:stream-orientation', active.streamLayout);
        }
      }
      const transport = active.target.transport;
      const res = msg.resolution ? ` • ${String(msg.resolution).toUpperCase()}` : '';
      const fps = msg.fps ? ` • ${msg.fps} fps` : '';
      if (cameraReady) {
        setStatus('connected', `Transmitindo de ${label}${res}${fps}`, `via ${transport.toUpperCase()}`, {
          transport,
          deviceName: label
        });
      } else {
        setStatus('connected', `Conectado a ${label}`, msg.cameraError || 'Aguardando permissão da câmera...', {
          transport,
          deviceName: label
        });
      }
    }
    broadcast('camcore:producer-status', msg);
    return;
  }

  if (msg.type === 'pong') return;
  if (msg.type === 'error') {
    setStatus('error', 'Erro no servidor Android', msg.message || 'Erro desconhecido');
  }
}

/* ------------------------------------------------------------------ */
/* Mídia                                                               */
/* ------------------------------------------------------------------ */

function jpegSize(buffer) {
  if (!buffer || buffer.length < 4) return null;
  if (buffer[0] !== 0xff || buffer[1] !== 0xd8) return null;
  let i = 2;
  while (i + 9 < buffer.length) {
    if (buffer[i] !== 0xff) { i++; continue; }
    const marker = buffer[i + 1];
    if (marker === 0xd8 || marker === 0xd9) { i += 2; continue; }
    if (i + 3 >= buffer.length) break;
    const length = buffer.readUInt16BE(i + 2);
    if (length < 2) break;
    if (marker >= 0xc0 && marker <= 0xc3) {
      return { height: buffer.readUInt16BE(i + 5), width: buffer.readUInt16BE(i + 7) };
    }
    i += 2 + length;
  }
  return null;
}

function h264HasIdr(buf) {
  let pos = 0;
  while (pos + 4 <= buf.length) {
    const sc = buf.indexOf(H264_START_CODE, pos);
    if (sc < 0 || sc + 3 >= buf.length) return false;
    const nalType = buf[sc + 3] & 0x1f;
    if (nalType === 5) return true;
    pos = sc + 3;
  }
  return false;
}

function handleBinary(data) {
  if (!data || data.length < 2) return;
  const type = data[0];
  const payload = data.subarray(1);
  if (type === MEDIA_VIDEO) {
    // Fallback legado: MJPEG (tipo 1).
    frameStats.videoFrames++;
    frameStats.bytes += payload.length;
    const size = jpegSize(payload);
    if (size && size.width && size.height) {
      frameStats.width = size.width;
      frameStats.height = size.height;
      lastVideoSize = size;
      // NUNCA reinicia/renomeia o v4l2loopback só porque a resolução mudou.
    }
    feedVirtualCam(payload, 'mjpeg');

    // Controle de fluxo: se o renderer estiver atrasado, descarta quadros.
    if (pendingVideo < 4) {
      pendingVideo++;
      broadcast('camcore:media', MEDIA_VIDEO, payload);
    }
  } else if (type === MEDIA_H264) {
    // Servidor Android V1.12: access unit H.264 Annex-B (tipo 3).
    frameStats.videoFrames++;
    frameStats.bytes += payload.length;
    if (active) active.codec = 'h264';
    // Só começa a alimentar o decoder em um keyframe (IDR) para evitar
    // erros de PPS/SPS e atraso ao conectar no meio de um GOP.
    const isKey = h264HasIdr(payload);
    if (isKey) {
      virtualCam.synced = true;
      previewSynced = true;
    }
    if (virtualCam.synced) feedVirtualCam(payload, 'h264');
    if (previewSynced) feedPreviewH264(payload);
  } else if (type === MEDIA_AUDIO) {
    frameStats.audioChunks++;
    frameStats.audioBytes += payload.length;
    frameStats.bytes += payload.length;
    broadcast('camcore:media', MEDIA_AUDIO, payload);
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
    broadcast('camcore:stats', stats);
    frameStats.videoFrames = 0;
    frameStats.audioChunks = 0;
    frameStats.bytes = 0;
    frameStats.audioBytes = 0;
    frameStats.lastAt = now;
  }, 1000);
}

/* ------------------------------------------------------------------ */
/* Câmera virtual (v4l2loopback)                                       */
/* ------------------------------------------------------------------ */

function updateVirtualCamAvailability(force = false) {
  const exists = fs.existsSync(VIRTUAL_DEVICE);
  if (force || (exists !== virtualCam.available && !ffmpeg)) {
    virtualCam.available = exists;
    if (!ffmpeg) {
      virtualCam.message = exists
        ? 'Câmera virtual pronta'
        : 'v4l2loopback não carregado (execute o instalador .deb/.sh ou modprobe)';
    }
    broadcast('camcore:virtualcam', virtualCam);
  }
}

function getVirtualCamFormat() {
  try {
    const out = execFileSync('v4l2-ctl', ['-d', VIRTUAL_DEVICE, '--get-fmt-video'], {
      encoding: 'utf8',
      timeout: 1500,
      stdio: ['ignore', 'pipe', 'ignore']
    });
    const match = out.match(/Width\/Height\s*:\s*(\d+)\/(\d+)/);
    if (match) {
      const width = Number(match[1]);
      const height = Number(match[2]);
      if (width > 0 && height > 0) return { width, height };
    }
  } catch (_) {}
  return null;
}

function trySetVirtualCamFormat(width, height) {
  try {
    execFileSync('v4l2-ctl', [
      '-d', VIRTUAL_DEVICE,
      '--set-fmt-video', `width=${width},height=${height},pixelformat=YU12`
    ], { encoding: 'utf8', timeout: 1500, stdio: ['ignore', 'pipe', 'ignore'] });
    return true;
  } catch (_) {
    return false;
  }
}

/*
 * Formato FIXO da câmera virtual.
 *
 * O v4l2loopback não deixa trocar o formato enquanto alguém está lendo
 * (ex.: OBS com a fonte ativa). Se o celular mudar de 720p para 480p e o
 * ffmpeg escrever quadros menores que o formato anunciado, o OBS gera
 * imagem borrada/cortada. A solução definitiva é escolher o formato UMA vez
 * ao iniciar o streaming e sempre escalar/padronizar os quadros para ele.
 */
function chooseFixedVirtualCamSize() {
  if (virtualCam.targetWidth > 0 && virtualCam.targetHeight > 0) {
    return { width: virtualCam.targetWidth, height: virtualCam.targetHeight };
  }
  const desired = lastVideoSize && lastVideoSize.width > 0 && lastVideoSize.height > 0
    ? { width: lastVideoSize.width, height: lastVideoSize.height }
    : { width: 1280, height: 720 };
  const current = getVirtualCamFormat();
  if (trySetVirtualCamFormat(desired.width, desired.height)) {
    return desired;
  }
  if (current) return current;
  return desired;
}

function ensureVirtualCam(kind = 'h264') {
  updateVirtualCamAvailability();
  if (!virtualCam.available) return;
  if (ffmpeg) {
    if (ffmpegKind && ffmpegKind !== kind) {
      stopVirtualCam();
    } else {
      return;
    }
  }
  if (Date.now() < ffmpegRestartAt) return;

  const target = chooseFixedVirtualCamSize();
  virtualCam.targetWidth = target.width;
  virtualCam.targetHeight = target.height;
  virtualCam.width = target.width;
  virtualCam.height = target.height;
  virtualCam.input = kind;
  ffmpegKind = kind;

  const scale = [
    `scale=${target.width}:${target.height}:force_original_aspect_ratio=decrease`,
    `pad=${target.width}:${target.height}:(ow-iw)/2:(oh-ih)/2:color=black`,
    'setsar=1',
    'format=yuv420p'
  ].join(',');

  // Baixa latência: sem frame threading do decoder (o padrão do ffmpeg
  // segura vários quadros e adiciona ~0,7-1 s de atraso no H.264) e sem
  // duplicação/espera de timestamps na saída.
  const inputArgs = kind === 'mjpeg'
    ? ['-threads', '1', '-f', 'mjpeg', '-framerate', '30', '-i', 'pipe:0']
    : ['-threads', '1', '-flags', 'low_delay',
       '-f', 'h264', '-framerate', '30', '-i', 'pipe:0'];

  const args = [
    '-hide_banner',
    '-loglevel', 'error',
    ...inputArgs,
    '-fps_mode', 'passthrough',
    '-vf', scale,
    '-f', 'v4l2',
    '-pix_fmt', 'yuv420p',
    VIRTUAL_DEVICE
  ];
  try {
    ffmpeg = spawn('ffmpeg', args, { stdio: ['pipe', 'ignore', 'pipe'] });
  } catch (err) {
    virtualCam.running = false;
    virtualCam.message = `ffmpeg não iniciou: ${err.message}`;
    broadcast('camcore:virtualcam', virtualCam);
    return;
  }
  ffmpegStderr = '';
  virtualCam.running = true;
  virtualCam.message = kind === 'h264'
    ? `H.264 -> câmera virtual ${target.width}x${target.height}`
    : `MJPEG -> câmera virtual ${target.width}x${target.height}`;
  broadcast('camcore:virtualcam', virtualCam);

  const proc = ffmpeg;
  proc.stderr.on('data', (chunk) => {
    if (ffmpeg === proc) ffmpegStderr = (ffmpegStderr + chunk.toString()).slice(-2000);
  });
  proc.on('error', (err) => {
    if (ffmpeg !== proc) return;
    ffmpeg = null;
    ffmpegKind = null;
    virtualCam.running = false;
    virtualCam.message = `Erro no ffmpeg: ${err.message}`;
    broadcast('camcore:virtualcam', virtualCam);
    ffmpegRestartAt = Date.now() + 5000;
  });
  proc.on('exit', () => {
    if (ffmpeg !== proc) return;
    ffmpeg = null;
    ffmpegKind = null;
    virtualCam.running = false;
    virtualCam.synced = false;
    virtualCam.targetWidth = 0;
    virtualCam.targetHeight = 0;
    ffmpegRestartAt = Date.now() + 1500;
    if (ffmpegStderr) {
      virtualCam.message = `ffmpeg parou: ${ffmpegStderr.split('\n').filter(Boolean).slice(-2).join(' | ')}`;
    } else {
      virtualCam.message = 'ffmpeg parou; reiniciando...';
    }
    broadcast('camcore:virtualcam', virtualCam);
  });
  proc.stdin.on('error', () => {});
}

function feedVirtualCam(frame, kind = 'h264') {
  if (!virtualCam.available) return;
  if (!ffmpeg) ensureVirtualCam(kind);
  if (!ffmpeg || !ffmpeg.stdin || ffmpeg.stdin.destroyed) return;
  // Não descartar um access unit H.264 isolado (corromperia o GOP até o
  // próximo keyframe). Se o decoder realmente ficar para trás, reinicia e
  // re-sincroniza no próximo IDR para manter a latência baixa.
  if (kind === 'h264' && ffmpeg.stdin.writableLength > 2 * 1024 * 1024) {
    virtualCam.synced = false;
    stopVirtualCam();
    return;
  }
  try {
    ffmpeg.stdin.write(frame);
  } catch (_) {}
}

/* Preview leve para a janela do cliente (não interfere na câmera virtual). */
function ensurePreviewDecoder() {
  if (previewFfmpeg) return;
  if (Date.now() < previewRestartAt) return;
  try {
    previewFfmpeg = spawn('ffmpeg', [
      '-hide_banner', '-loglevel', 'error',
      // Decoder de baixa latência (sem frame threading).
      '-threads', '1', '-flags', 'low_delay',
      '-f', 'h264', '-framerate', '30', '-i', 'pipe:0',
      // Preview com a mesma resolução do stream (até 1280 px no maior lado)
      // e 30 fps; a câmera virtual continua recebendo o H.264 original.
      '-vf', 'fps=30,scale=1280:1280:force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuvj420p',
      '-c:v', 'mjpeg', '-q:v', '2',
      '-flush_packets', '1',
      '-f', 'mjpeg', 'pipe:1'
    ], { stdio: ['pipe', 'pipe', 'ignore'] });
  } catch (_) {
    previewFfmpeg = null;
    previewRestartAt = Date.now() + 3000;
    return;
  }
  previewBuffer = Buffer.alloc(0);
  const proc = previewFfmpeg;
  proc.stdout.on('data', (chunk) => feedPreviewJpeg(chunk));
  proc.stdin.on('error', () => {});
  proc.on('error', () => {
    if (previewFfmpeg === proc) { previewFfmpeg = null; previewSynced = false; }
    previewRestartAt = Date.now() + 3000;
  });
  proc.on('exit', () => {
    if (previewFfmpeg === proc) { previewFfmpeg = null; previewSynced = false; }
    previewRestartAt = Date.now() + 1000;
  });
}

function feedPreviewH264(frame) {
  ensurePreviewDecoder();
  const proc = previewFfmpeg;
  if (!proc || !proc.stdin || proc.stdin.destroyed) return;
  if (proc.stdin.writableLength > 1024 * 1024) {
    // Não descarta P-frames: reinicia o preview e espera o próximo IDR.
    previewSynced = false;
    stopPreviewDecoder();
    return;
  }
  try { proc.stdin.write(frame); } catch (_) {}
}

function feedPreviewJpeg(chunk) {
  if (!chunk || !chunk.length) return;
  previewBuffer = previewBuffer.length ? Buffer.concat([previewBuffer, chunk]) : chunk;
  const soi = Buffer.from([0xff, 0xd8]);
  const eoi = Buffer.from([0xff, 0xd9]);
  let guard = 0;
  while (guard++ < 20) {
    const start = previewBuffer.indexOf(soi);
    if (start < 0) {
      if (previewBuffer.length > 2) previewBuffer = previewBuffer.subarray(previewBuffer.length - 1);
      break;
    }
    const end = previewBuffer.indexOf(eoi, start + 2);
    if (end < 0) {
      if (start > 0) previewBuffer = previewBuffer.subarray(start);
      break;
    }
    const jpeg = previewBuffer.subarray(start, end + 2);
    previewBuffer = previewBuffer.subarray(end + 2);
    if (pendingVideo < 2) {
      pendingVideo++;
      broadcast('camcore:media', MEDIA_VIDEO, jpeg);
    }
  }
  if (previewBuffer.length > 3 * 1024 * 1024) previewBuffer = Buffer.alloc(0);
}

function stopPreviewDecoder() {
  const proc = previewFfmpeg;
  previewFfmpeg = null;
  previewSynced = false;
  previewBuffer = Buffer.alloc(0);
  if (proc) {
    try { proc.stdin.end(); } catch (_) {}
    try { proc.kill('SIGTERM'); } catch (_) {}
  }
}

function restartVirtualCam() {
  const kind = ffmpegKind || (active && active.codec === 'mjpeg' ? 'mjpeg' : 'h264');
  if (ffmpeg) {
    try { ffmpeg.stdin.end(); } catch (_) {}
    try { ffmpeg.kill('SIGTERM'); } catch (_) {}
    ffmpeg = null;
  }
  ffmpegKind = null;
  virtualCam.running = false;
  virtualCam.synced = false;
  virtualCam.targetWidth = 0;
  virtualCam.targetHeight = 0;
  ffmpegRestartAt = Date.now() + 400;
  stopPreviewDecoder();
  broadcast('camcore:virtualcam', virtualCam);
  // O próximo frame (ou este, se chamado antes de escrever) inicia no formato fixo.
  if (kind) ensureVirtualCam(kind);
}

function stopVirtualCam() {
  if (ffmpeg) {
    try { ffmpeg.stdin.end(); } catch (_) {}
    try { ffmpeg.kill('SIGTERM'); } catch (_) {}
    ffmpeg = null;
  }
  ffmpegKind = null;
  virtualCam.running = false;
  virtualCam.synced = false;
  virtualCam.targetWidth = 0;
  virtualCam.targetHeight = 0;
  virtualCam.input = null;
  stopPreviewDecoder();
  broadcast('camcore:virtualcam', virtualCam);
}

async function enableVirtualCam() {
  updateVirtualCamAvailability();
  if (virtualCam.available) {
    await sleep(300);
    updateVirtualCamAvailability();
    return { ok: true, ...virtualCam };
  }

  const attempts = [
    ['pkexec', ['modprobe', 'v4l2loopback', 'video_nr=10', 'card_label=Camcore Virtual Cam', 'exclusive_caps=1']],
    ['sudo', ['-n', 'modprobe', 'v4l2loopback', 'video_nr=10', 'card_label=Camcore Virtual Cam', 'exclusive_caps=1']]
  ];
  let lastError = '';
  for (const [cmd, args] of attempts) {
    try {
      await execFileAsync(cmd, args, { timeout: 20000 });
      await sleep(800);
      updateVirtualCamAvailability();
      if (virtualCam.available) return { ok: true, ...virtualCam };
    } catch (err) {
      lastError = err.message || String(err);
    }
  }
  virtualCam.message = `Não foi possível carregar o v4l2loopback. Use o instalador .deb/.sh. (${lastError})`;
  broadcast('camcore:virtualcam', virtualCam);
  return { ok: false, ...virtualCam };
}

/* ------------------------------------------------------------------ */
/* Estado para a interface                                             */
/* ------------------------------------------------------------------ */

function getState() {
  return {
    platform: 'linux',
    version: pkg.version,
    wsPort: WS_PORT,
    discoveryPort: DISCOVERY_PORT,
    status,
    devices: Array.from(devices.values()),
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
    virtualCam,
    autoConnect,
    localIps: localAddresses(),
    adbAvailable,
    adbDevices: Array.from(adbPorts.keys())
  };
}

function resolveTarget(target) {
  if (!target) return null;
  if (typeof target === 'string') {
    const found = devices.get(target);
    if (found) return found;
    // IDs internos que já não existem na lista não devem virar "hosts".
    if (/^(usb|wifi|manual):/i.test(target)) return null;
    return parseManualTarget(target);
  }
  if (target.id && devices.has(target.id)) return devices.get(target.id);
  if (target.ip) {
    return {
      id: target.id || `manual:${target.ip}:${target.port || WS_PORT}`,
      name: target.name || target.ip,
      ip: target.ip,
      port: Number(target.port) || WS_PORT,
      transport: target.transport || 'manual',
      serial: target.serial || null
    };
  }
  return null;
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
      const [h, p] = value.split(':');
      host = h;
      port = Number(p) || WS_PORT;
    } else if (colonCount === 0) {
      host = value;
    }
    // Mais de um ':' => IPv6 sem colchetes.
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

/* ------------------------------------------------------------------ */
/* Janela                                                              */
/* ------------------------------------------------------------------ */

function maybeAdaptWindowToStreamAspect(ratio) {
  const value = Number(ratio);
  if (!value || !Number.isFinite(value) || value <= 0) return;
  const nextOrientation = value >= 1 ? 'landscape' : 'portrait';
  if (nextOrientation !== lastOrientation || Math.abs(value - currentStreamAspect) > 0.05) {
    adaptWindowToStreamAspect(value);
  }
}

function adaptWindowToStreamAspect(ratio) {
  if (!mainWindow || mainWindow.isDestroyed() || mainWindow.isMaximized() || mainWindow.isFullScreen()) return;
  if (!ratio || !Number.isFinite(ratio) || ratio <= 0) return;

  currentStreamAspect = ratio;
  const orientation = ratio >= 1 ? 'landscape' : 'portrait';
  const [curW, curH] = mainWindow.getContentSize();
  const area = Math.max(curW * curH, orientation === 'portrait' ? 420 * 740 : 960 * 540);

  let targetW;
  let targetH;
  if (orientation === 'portrait') {
    targetH = Math.round(Math.min(920, Math.max(640, Math.sqrt(area / ratio))));
    targetW = Math.round(targetH * ratio);
    if (targetW < 360) {
      targetW = 360;
      targetH = Math.round(targetW / ratio);
    }
  } else {
    targetW = Math.round(Math.min(1360, Math.max(860, Math.sqrt(area * ratio))));
    targetH = Math.round(targetW / ratio);
    if (targetH < 480) {
      targetH = 480;
      targetW = Math.round(targetH * ratio);
    }
  }

  lastOrientation = orientation;
  mainWindow.setContentSize(targetW, targetH, true);
}

function createWindow() {
  const iconPath = path.join(__dirname, 'ui/logo.png');
  let appIcon = nativeImage.createFromPath(iconPath);
  if (appIcon.isEmpty()) {
    appIcon = nativeImage.createFromPath(path.join(__dirname, 'build/icons/512x512.png'));
  }

  mainWindow = new BrowserWindow({
    width: 1120,
    height: 700,
    minWidth: 520,
    minHeight: 400,
    show: false,
    center: true,
    title: APP_NAME,
    backgroundColor: '#05080f',
    autoHideMenuBar: true,
    icon: appIcon,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      backgroundThrottling: false,
      autoplayPolicy: 'no-user-gesture-required'
    }
  });

  if (process.platform === 'linux') {
    mainWindow.setIcon(appIcon);
  }
  Menu.setApplicationMenu(null);
  mainWindow.setMenuBarVisibility(false);
  mainWindow.loadFile(path.join(__dirname, 'ui/index.html'));

  mainWindow.once('ready-to-show', () => {
    if (!mainWindow || mainWindow.isDestroyed()) return;
    mainWindow.show();
    mainWindow.focus();
    mainWindow.moveTop();
  });

  mainWindow.on('closed', () => {
    mainWindow = null;
  });

  mainWindow.webContents.on('did-finish-load', () => {
    broadcast('camcore:status', status);
    broadcastDevices();
    broadcast('camcore:virtualcam', virtualCam);
    if (active) broadcast('camcore:active', getState().active);
  });
}

/* ------------------------------------------------------------------ */
/* IPC                                                                 */
/* ------------------------------------------------------------------ */

function registerIpc() {
  ipcMain.handle('camcore:get-state', () => getState());

  ipcMain.handle('camcore:connect', async (_event, target) => {
    const resolved = resolveTarget(target);
    if (!resolved) return { ok: false, error: 'Endereço inválido' };
    userDisconnected = false;
    manualSelection = true;
    await connectToDevice(resolved, { manual: true });
    return { ok: true, target: resolved };
  });

  ipcMain.handle('camcore:connect-manual', async (_event, raw) => {
    const target = parseManualTarget(raw);
    if (!target) return { ok: false, error: 'Informe um IPv4, IPv6 ou endereço ws:// válido.' };
    userDisconnected = false;
    manualSelection = true;
    await connectToDevice(target, { manual: true });
    return { ok: true, target };
  });

  ipcMain.on('camcore:disconnect', () => {
    userDisconnected = true;
    manualSelection = false;
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
    lockedTarget = null;
    saveSettings();
    closeSocket('Desconectado pelo usuário');
  });

  ipcMain.on('camcore:set-auto', (_event, value) => {
    autoConnect = !!value;
    userDisconnected = false;
    manualSelection = false;
    if (autoConnect) {
      lockedTarget = null;
      maybeAutoConnect();
    }
    saveSettings();
    broadcast('camcore:auto', autoConnect);
  });

  ipcMain.on('camcore:control', (_event, payload) => {
    if (!payload || typeof payload !== 'object') return;
    sendControl(payload);
  });

  ipcMain.on('camcore:refresh', () => {
    sendDiscovery();
    updateAdb();
    broadcastDevices();
  });

  ipcMain.on('camcore:frame-ack', () => {
    pendingVideo = Math.max(0, pendingVideo - 1);
  });

  ipcMain.on('camcore:set-stream-aspect', (_event, ratio) => {
    maybeAdaptWindowToStreamAspect(ratio);
  });

  ipcMain.on('camcore:shutdown-session', () => {
    quitting = true;
    sendJson({ type: 'shutdown_session' });
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
    cleanup();
    app.quit();
  });

  ipcMain.on('camcore:open-readme', () => {
    const readmePath = path.join(__dirname, 'README.md');
    try {
      if (fs.existsSync(readmePath)) {
        shell.openPath(readmePath);
        return;
      }
    } catch (_) {}
    shell.openExternal('https://github.com/Solmus/Camcore-Suite#readme');
  });

  ipcMain.handle('camcore:enable-virtual-cam', () => enableVirtualCam());

  ipcMain.handle('camcore:get-local-info', () => ({
    ips: localAddresses(),
    wsPort: WS_PORT,
    discoveryPort: DISCOVERY_PORT,
    hostname: os.hostname()
  }));

  ipcMain.on('camcore:open-external', (_event, url) => {
    if (typeof url === 'string' && /^https?:\/\//i.test(url)) shell.openExternal(url);
  });

  ipcMain.on('camcore:close-app', () => {
    quitting = true;
    cleanup();
    app.quit();
  });
}

/* ------------------------------------------------------------------ */
/* Ciclo de vida                                                       */
/* ------------------------------------------------------------------ */

function cleanup() {
  clearInterval(discoveryTimer);
  clearInterval(deviceSweepTimer);
  clearInterval(adbTimer);
  clearInterval(statsTimer);
  clearTimeout(reconnectTimer);
  clearInterval(wsHeartbeat);
  discoveryTimer = null;
  deviceSweepTimer = null;
  adbTimer = null;
  statsTimer = null;
  reconnectTimer = null;
  wsHeartbeat = null;
  if (udpSocket) {
    try { udpSocket.close(); } catch (_) {}
    udpSocket = null;
  }
  closeSocket(null, { silent: true });
  stopVirtualCam();
  removeAllForwards();
}

app.setName(APP_NAME);
if (process.platform === 'linux') {
  app.setDesktopName('camcore-client.desktop');
}
app.commandLine.appendSwitch('disable-background-timer-throttling');
app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');
if (process.platform === 'linux') {
  app.commandLine.appendSwitch('class', 'camcore-client');
}

const gotTheLock = app.requestSingleInstanceLock();
if (!gotTheLock) {
  app.quit();
} else {
  app.on('second-instance', () => {
    if (!mainWindow) return;
    if (mainWindow.isMinimized()) mainWindow.restore();
    mainWindow.show();
    mainWindow.focus();
    mainWindow.moveTop();
  });

  app.whenReady().then(() => {
    loadSettings();
    registerIpc();
    updateVirtualCamAvailability(true);
    startDiscovery();
    startAdbWatcher();
    startStats();
    createWindow();
    // Assim que o cliente abre: procura servidor via USB (ADB) e Wi-Fi (UDP)
    // e pareia automaticamente com o primeiro disponível (USB tem prioridade).
    setTimeout(() => {
      if (!autoConnect || userDisconnected || active || connecting) return;
      maybeAutoConnect();
    }, 800);
    // Fallback para o último destino salvo caso a descoberta UDP esteja bloqueada.
    setTimeout(() => {
      if (!autoConnect || userDisconnected || active || connecting) return;
      if (!lockedTarget || lockedTarget.transport === 'manual') return;
      if (hasUsbDevice() || devices.size > 0) return;
      connectToDevice(lockedTarget, { manual: false });
    }, 4500);
  });

  app.on('activate', () => {
    if (!mainWindow) createWindow();
    else {
      mainWindow.show();
      mainWindow.focus();
    }
  });

  app.on('before-quit', () => {
    quitting = true;
    cleanup();
  });

  app.on('window-all-closed', () => {
    app.quit();
  });
}
