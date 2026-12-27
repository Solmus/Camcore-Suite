package com.camcore.suite

import android.Manifest
import android.graphics.Color
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.net.wifi.WifiManager
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.format.Formatter
import android.view.Surface
import android.graphics.SurfaceTexture
import android.view.TextureView
import android.view.View
import android.widget.FrameLayout
import android.view.WindowManager
import android.webkit.*
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import org.java_websocket.WebSocket
import org.java_websocket.handshake.ClientHandshake
import org.java_websocket.server.WebSocketServer
import org.json.JSONArray
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.system.exitProcess

class MainActivity : AppCompatActivity() {

    private lateinit var webView: WebView
    private lateinit var previewView: TextureView
    private var previewSurface: Surface? = null
    private lateinit var nativeCapture: NativeCapture
    private var pendingNativeConfig: NativeCapture.Config? = null
    private var wsServer: CamcoreWsServer? = null
    private var discoverySocket: DatagramSocket? = null
    private var discoveryThread: Thread? = null
    private val discoveryRunning = AtomicBoolean(false)
    private var multicastLock: WifiManager.MulticastLock? = null
    private val wsPort = 8765
    private val discoveryPort = 8766
    private var sessionTerminated = false
    private var permissionRequestPending = false
    private var displayListener: DisplayManager.DisplayListener? = null
    @Volatile private var blackoutActive = false

    // Pump nativo de captura para quando o WebView está oculto (segundo plano,
    // split screen sem foco ou tela bloqueada): o Chromium limita os timers da
    // página a ~1 Hz, mas chamadas evaluateJavascript continuam no ritmo normal.
    private val uiHandler = Handler(Looper.getMainLooper())
    @Volatile private var nativeTickRunning = false
    @Volatile private var captureFps = 30
    private val nativeTickRunnable = object : Runnable {
        override fun run() {
            if (!nativeTickRunning) return
            if (!sessionTerminated) {
                try {
                    webView.evaluateJavascript(
                        "window.camcoreNativeTick && window.camcoreNativeTick();",
                        null
                    )
                } catch (_: Exception) {}
            }
            if (nativeTickRunning) {
                val interval = (1000L / captureFps.coerceIn(1, 60)).coerceAtLeast(8L)
                uiHandler.postDelayed(this, interval)
            }
        }
    }

    private val statusTickRunnable = object : Runnable {
        override fun run() {
            if (sessionTerminated) return
            notifyNativeStatusToUI()
            sendNativeStatusJson()
            uiHandler.postDelayed(this, 1000L)
        }
    }

    private fun startStatusTicker() {
        uiHandler.removeCallbacks(statusTickRunnable)
        uiHandler.postDelayed(statusTickRunnable, 500L)
    }

    private fun stopStatusTicker() {
        uiHandler.removeCallbacks(statusTickRunnable)
    }

    private fun startNativeTick() {
        if (nativeTickRunning || sessionTerminated) return
        nativeTickRunning = true
        uiHandler.removeCallbacks(nativeTickRunnable)
        uiHandler.post(nativeTickRunnable)
    }

    private fun stopNativeTick() {
        nativeTickRunning = false
        uiHandler.removeCallbacks(nativeTickRunnable)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        val root = FrameLayout(this)
        previewView = TextureView(this)
        root.addView(previewView, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.MATCH_PARENT
        ))
        webView = WebView(this).apply {
            setBackgroundColor(Color.TRANSPARENT)
            setLayerType(View.LAYER_TYPE_HARDWARE, null)
        }
        root.addView(webView, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.MATCH_PARENT
        ))
        setContentView(root)

        setupWebView()
        setupNativeCapture()
        setupDisplayListener()
        setupPreview()
        startWsServer()
        startDiscoveryResponder()
        webView.loadUrl("file:///android_asset/index.html")
        startStatusTicker()

        if (hasCameraPermission() && hasAudioPermission()) {
            startBackgroundService()
        } else {
            requestMissingPermissions()
        }
    }

    private fun setupDisplayListener() {
        val dm = getSystemService(DisplayManager::class.java) ?: return
        val listener = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(displayId: Int) {}
            override fun onDisplayRemoved(displayId: Int) {}
            override fun onDisplayChanged(displayId: Int) {
                if (::nativeCapture.isInitialized) {
                    nativeCapture.refreshOrientation()
                }
            }
        }
        displayListener = listener
        dm.registerDisplayListener(listener, Handler(Looper.getMainLooper()))
    }

    private fun setupPreview() {
        previewView.isOpaque = true
        previewView.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(st: SurfaceTexture, width: Int, height: Int) {
                try {
                    val surface = Surface(st)
                    previewSurface = surface
                    if (::nativeCapture.isInitialized) {
                        nativeCapture.setPreviewSurface(surface, width, height)
                    }
                } catch (_: Exception) {}
            }

            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, width: Int, height: Int) {
                if (::nativeCapture.isInitialized && previewSurface != null) {
                    nativeCapture.setPreviewSurface(previewSurface, width, height)
                }
            }

            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                val surface = previewSurface
                previewSurface = null
                if (::nativeCapture.isInitialized) {
                    nativeCapture.setPreviewSurface(null, 0, 0)
                }
                try { surface?.release() } catch (_: Exception) {}
                return true
            }

            override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
        }
    }

    private fun setupNativeCapture() {
        nativeCapture = NativeCapture(applicationContext, object : NativeCapture.Listener {
            override fun onH264(data: ByteArray, keyframe: Boolean) {
                wsServer?.broadcastBinary(3, data)
            }

            override fun onAudio(pcm: ByteArray) {
                wsServer?.broadcastBinary(2, pcm)
            }

            override fun onCaptureState() {
                runOnUiThread {
                    if (sessionTerminated) return@runOnUiThread
                    notifyNativeStatusToUI()
                    sendNativeStatusJson()
                }
            }
        })
    }

    private fun hasCameraPermission(): Boolean =
        ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    private fun hasAudioPermission(): Boolean =
        ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private fun notificationPermissionMissing(): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

    private fun requestMissingPermissions() {
        if (sessionTerminated) return
        val missing = mutableListOf<String>()
        if (!hasCameraPermission()) missing.add(Manifest.permission.CAMERA)
        if (!hasAudioPermission()) missing.add(Manifest.permission.RECORD_AUDIO)
        if (missing.isNotEmpty() && notificationPermissionMissing()) {
            missing.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        if (missing.isNotEmpty()) {
            if (!permissionRequestPending) {
                permissionRequestPending = true
                ActivityCompat.requestPermissions(this, missing.toTypedArray(), 101)
            }
        } else if (hasCameraPermission()) {
            startBackgroundService()
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 101) {
            permissionRequestPending = false
            if (hasCameraPermission()) {
                startBackgroundService()
            }
            val pending = pendingNativeConfig
            if (pending != null) {
                if (hasCameraPermission()) {
                    nativeCapture.start(pending)
                } else {
                    requestMissingPermissions()
                }
            }
        }
    }

    private fun startBackgroundService() {
        if (sessionTerminated || !hasCameraPermission()) return
        try {
            val intent = Intent(this, BackgroundService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                startForegroundService(intent)
            } else {
                startService(intent)
            }
        } catch (_: Exception) {}
    }

    private fun stopBackgroundService() {
        try { stopService(Intent(this, BackgroundService::class.java)) } catch (_: Exception) {}
    }

    private fun setupWebView() {
        val settings = webView.settings
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.mediaPlaybackRequiresUserGesture = false
        settings.allowFileAccess = true

        webView.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) {
                runOnUiThread { request.grant(request.resources) }
            }
        }

        webView.addJavascriptInterface(AndroidBridge(), "AndroidCamcoreBridge")
    }

    private fun startWsServer() {
        if (sessionTerminated) return
        stopWsServer()
        wsServer = CamcoreWsServer(wsPort)
        wsServer?.isReuseAddr = true
        wsServer?.start()
    }

    private fun stopWsServer() {
        try { wsServer?.stop(100) } catch (_: Exception) {}
        wsServer = null
    }

    private fun startDiscoveryResponder() {
        if (sessionTerminated || discoveryRunning.get()) return
        discoveryRunning.set(true)
        acquireMulticastLock()
        discoveryThread = Thread({
            try {
                DatagramSocket(null).use { socket ->
                    socket.reuseAddress = true
                    socket.broadcast = true
                    socket.bind(InetSocketAddress(discoveryPort))
                    discoverySocket = socket
                    val buf = ByteArray(2048)
                    while (discoveryRunning.get() && !sessionTerminated) {
                        try {
                            val packet = DatagramPacket(buf, buf.size)
                            socket.receive(packet)
                            val msg = String(packet.data, 0, packet.length, Charsets.UTF_8)
                            val json = try { JSONObject(msg) } catch (_: Exception) { null } ?: continue
                            if (json.optString("magic") != "camcore") continue
                            if (json.optString("type") != "discover") continue

                            val localIp = getLocalIpAddress() ?: continue
                            val deviceId = try {
                                android.provider.Settings.Secure.getString(
                                    contentResolver,
                                    android.provider.Settings.Secure.ANDROID_ID
                                )
                            } catch (_: Exception) { null }
                            val offer = JSONObject().apply {
                                put("magic", "camcore")
                                put("type", "offer")
                                put("name", android.os.Build.MODEL ?: "Android")
                                put("deviceId", deviceId ?: android.os.Build.MODEL ?: "android")
                                put("ip", localIp)
                                put("port", wsPort)
                                put("version", 2)
                            }
                            val data = offer.toString().toByteArray(Charsets.UTF_8)
                            val response = DatagramPacket(data, data.size, packet.address, packet.port)
                            try { socket.send(response) } catch (_: Exception) {}
                        } catch (_: Exception) {
                            if (!discoveryRunning.get() || sessionTerminated) break
                        }
                    }
                }
            } catch (_: Exception) {
            } finally {
                discoverySocket = null
                discoveryRunning.set(false)
            }
        }, "camcore-discovery")
        discoveryThread?.isDaemon = true
        discoveryThread?.start()
    }

    private fun stopDiscoveryResponder() {
        discoveryRunning.set(false)
        try { discoverySocket?.close() } catch (_: Exception) {}
        discoverySocket = null
        try { discoveryThread?.interrupt() } catch (_: Exception) {}
        discoveryThread = null
        releaseMulticastLock()
    }

    private fun acquireMulticastLock() {
        try {
            val wm = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
            if (multicastLock == null) {
                multicastLock = wm.createMulticastLock("camcore-discovery").apply {
                    setReferenceCounted(false)
                }
            }
            multicastLock?.acquire()
        } catch (_: Exception) {}
    }

    private fun releaseMulticastLock() {
        try { multicastLock?.release() } catch (_: Exception) {}
        multicastLock = null
    }

    private fun getLocalIpAddress(): String? {
        try {
            val interfaces = NetworkInterface.getNetworkInterfaces() ?: return null
            var fallback: String? = null
            for (iface in interfaces.asSequence()) {
                if (!iface.isUp || iface.isLoopback) continue
                for (addr in iface.inetAddresses.asSequence()) {
                    if (addr is Inet4Address && !addr.isLoopbackAddress) {
                        val host = addr.hostAddress ?: continue
                        if (host == "0.0.0.0") continue
                        // Prioriza a interface Wi-Fi quando existir.
                        if (iface.name.startsWith("wlan")) return host
                        if (fallback == null) fallback = host
                    }
                }
            }
            return fallback
        } catch (_: Exception) {
            return null
        }
    }

    override fun onResume() {
        super.onResume()
        stopNativeTick()
        if (::nativeCapture.isInitialized) nativeCapture.refreshOrientation()
        applyBlackoutState()
    }

    private fun applyBlackoutState() {
        val lp = window.attributes
        if (blackoutActive) {
            if (lp.screenBrightness != 0.01f) {
                lp.screenBrightness = 0.01f
                window.attributes = lp
            }
            // Libera o timeout do sistema para o painel desligar de verdade.
            // O WakeLock parcial do BackgroundService mantém câmera/rede ativas.
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            if (lp.screenBrightness != WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE) {
                lp.screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                window.attributes = lp
            }
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        previewView.visibility = if (blackoutActive) View.INVISIBLE else View.VISIBLE
        if (::nativeCapture.isInitialized) nativeCapture.setPreviewEnabled(!blackoutActive)
    }

    override fun onPause() {
        // A captura agora é nativa e independente da WebView.
        super.onPause()
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        if (::nativeCapture.isInitialized) nativeCapture.refreshOrientation()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        // Voltar mantém a sessão ativa em segundo plano; só o botão vermelho encerra.
        moveTaskToBack(true)
    }

    override fun onDestroy() {
        stopNativeTick()
        stopStatusTicker()
        displayListener?.let {
            try { getSystemService(DisplayManager::class.java)?.unregisterDisplayListener(it) } catch (_: Exception) {}
        }
        displayListener = null
        if (::nativeCapture.isInitialized && (sessionTerminated || isFinishing || isChangingConfigurations)) {
            try { nativeCapture.release() } catch (_: Exception) {}
        }
        super.onDestroy()
    }

    private fun terminateEverything() {
        if (sessionTerminated) return
        sessionTerminated = true
        stopNativeTick()
        stopStatusTicker()
        try { if (::nativeCapture.isInitialized) nativeCapture.release() } catch (_: Exception) {}
        pendingNativeConfig = null
        stopDiscoveryResponder()
        stopWsServer()
        stopBackgroundService()
        runOnUiThread {
            try {
                webView.loadUrl("about:blank")
                webView.destroy()
            } catch (_: Exception) {}
            finishAffinity()
            exitProcess(0)
        }
    }

    private fun applyPendingNativeConfig(cfg: NativeCapture.Config): Boolean {
        pendingNativeConfig = cfg
        if (!hasCameraPermission()) {
            requestMissingPermissions()
            return false
        }
        if (hasAudioPermission()) startBackgroundService()
        nativeCapture.start(cfg)
        notifyNativeStatusToUI()
        sendNativeStatusJson()
        return true
    }

    private fun notifyNativeStatusToUI() {
        if (!::nativeCapture.isInitialized || sessionTerminated) return
        try {
            val status = nativeCapture.getStatus().toString()
            webView.evaluateJavascript(
                "window.camcoreNativeStatus && window.camcoreNativeStatus($status);",
                null
            )
        } catch (_: Exception) {}
    }

    private fun buildNativeStatusJson(): String? {
        if (!::nativeCapture.isInitialized || sessionTerminated) return null
        return try {
            val cfg = nativeCapture.getConfig()
            val st = nativeCapture.getStatus()
            val consumers = wsServer?.consumerCount() ?: 0
            val videoReady = st.optBoolean("videoReady", false)
            val audioReady = st.optBoolean("audioReady", false)
            JSONObject().apply {
                put("type", "status")
                put("codec", "h264")
                put("videoEnabled", cfg.videoEnabled)
                put("audioEnabled", cfg.audioEnabled)
                put("resolution", st.optString("resolution", cfg.resolution))
                put("fps", st.optInt("fps", cfg.fps))
                put("requestedResolution", cfg.resolution)
                put("requestedFps", cfg.fps)
                put("deviceName", android.os.Build.MODEL ?: "Android")
                put("facing", cfg.facing)
                put("width", st.optInt("width", 0))
                put("height", st.optInt("height", 0))
                put("rotation", st.optInt("rotation", 0))
                put("cameraReady", videoReady || audioReady)
                put("videoReady", videoReady)
                put("audioReady", audioReady)
                put("streaming", consumers > 0 && videoReady && cfg.videoEnabled)
                put("consumers", consumers)
                put("autoRotate", cfg.autoRotate)
                put("flipH", cfg.flipH)
                put("flipV", cfg.flipV)
                put("error", st.optString("error", ""))
                put("native", true)
            }.toString()
        } catch (_: Exception) {
            null
        }
    }

    private fun sendNativeStatusJson() {
        val server = wsServer ?: return
        val json = buildNativeStatusJson() ?: return
        server.broadcastJson(json)
    }

    private fun handleConsumerControl(cmd: JSONObject) {
        if (!::nativeCapture.isInitialized || sessionTerminated) return
        nativeCapture.applyRemoteControl(cmd)
        notifyNativeStatusToUI()
        // Atualiza a UI (sem reaplicar no nativo) e ecoa o controle para a página.
        val uiCmd = JSONObject(cmd.toString()).apply { put("type", "ui_control") }
        try {
            webView.evaluateJavascript(
                "window.camcoreApplyRemoteControl && window.camcoreApplyRemoteControl(${uiCmd.toString()});",
                null
            )
        } catch (_: Exception) {}
        sendNativeStatusJson()
    }

    inner class AndroidBridge {
        @JavascriptInterface
        fun requestPermissions() {
            runOnUiThread { requestMissingPermissions() }
        }

        @JavascriptInterface
        fun setCaptureFps(fps: Int) {
            captureFps = fps.coerceIn(1, 60)
        }

        @JavascriptInterface
        fun openExternal(url: String) {
            runOnUiThread {
                try {
                    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
                    startActivity(intent)
                } catch (_: Exception) {}
            }
        }

        @JavascriptInterface
        fun startNativeCapture(
            resolution: String,
            fps: Int,
            facing: String,
            videoEnabled: Boolean,
            audioEnabled: Boolean,
            flipH: Boolean,
            flipV: Boolean
        ): Boolean {
            if (sessionTerminated) return false
            val cfg = NativeCapture.Config(
                resolution = if (resolution.isBlank()) "720p" else resolution,
                fps = fps.coerceIn(1, 60),
                facing = if (facing == "user") "user" else "environment",
                videoEnabled = videoEnabled,
                audioEnabled = audioEnabled,
                flipH = flipH,
                flipV = flipV,
                autoRotate = true
            )
            return applyPendingNativeConfig(cfg)
        }

        @JavascriptInterface
        fun stopNativeCapture() {
            if (::nativeCapture.isInitialized) nativeCapture.stop()
            pendingNativeConfig = null
        }

        @JavascriptInterface
        fun setNativeVideoEnabled(enabled: Boolean) {
            if (!::nativeCapture.isInitialized) return
            nativeCapture.update(videoEnabled = enabled)
        }

        @JavascriptInterface
        fun setNativeAudioEnabled(enabled: Boolean) {
            if (!::nativeCapture.isInitialized) return
            nativeCapture.update(audioEnabled = enabled)
        }

        @JavascriptInterface
        fun setNativeFlip(flipH: Boolean, flipV: Boolean) {
            if (::nativeCapture.isInitialized) nativeCapture.update(flipH = flipH, flipV = flipV)
        }

        @JavascriptInterface
        fun setNativeAutoRotate(enabled: Boolean) {
            if (::nativeCapture.isInitialized) nativeCapture.update(autoRotate = enabled)
        }

        @JavascriptInterface
        fun triggerNativeAutoFocus() {
            if (::nativeCapture.isInitialized) nativeCapture.applyRemoteControl(JSONObject().put("action", "autofocus"))
        }

        @JavascriptInterface
        fun getNativeStatus(): String {
            if (!::nativeCapture.isInitialized) return "{}"
            return nativeCapture.getStatus().toString()
        }

        @JavascriptInterface
        fun getServerInfo(): String {
            val wm = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
            val ip = Formatter.formatIpAddress(wm.connectionInfo.ipAddress)
            val ips = JSONArray().apply { put(ip) }
            return JSONObject().apply {
                put("ips", ips)
                put("port", wsPort)
                put("consumers", wsServer?.consumerCount() ?: 0)
                put("wsRunning", wsServer != null && !sessionTerminated)
                put("deviceName", android.os.Build.MODEL)
                if (::nativeCapture.isInitialized) {
                    val st = nativeCapture.getStatus()
                    put("codec", st.optString("codec", "h264"))
                    put("videoReady", st.optBoolean("videoReady", false))
                    put("audioReady", st.optBoolean("audioReady", false))
                    put("width", st.optInt("width", 0))
                    put("height", st.optInt("height", 0))
                    put("nativeError", st.optString("error", ""))
                }
            }.toString()
        }

        @JavascriptInterface
        fun setLowBrightness(enable: Boolean) {
            runOnUiThread {
                blackoutActive = enable
                applyBlackoutState()
            }
        }

        @JavascriptInterface
        fun restartServers() {
            if (!sessionTerminated) {
                startWsServer()
                startDiscoveryResponder()
            }
        }

        @JavascriptInterface
        fun exitAppCompletely() {
            terminateEverything()
        }
    }

    inner class CamcoreWsServer(port: Int) : WebSocketServer(InetSocketAddress(port)) {
        private var producer: WebSocket? = null
        private val consumers = mutableSetOf<WebSocket>()

        fun consumerCount(): Int = synchronized(consumers) { consumers.size }

        fun broadcastBinary(type: Int, payload: ByteArray) {
            if (sessionTerminated || payload.isEmpty()) return
            val frame = ByteArray(1 + payload.size)
            frame[0] = type.toByte()
            System.arraycopy(payload, 0, frame, 1, payload.size)
            synchronized(consumers) {
                val it = consumers.iterator()
                while (it.hasNext()) {
                    val c = it.next()
                    if (!c.isOpen) { it.remove(); continue }
                    try {
                        // NUNCA descartar quadros H.264/áudio aqui: P-frames dependem
                        // dos anteriores e um descarte corrompe o vídeo até o próximo
                        // keyframe (artefatos/travamentos). O envio é enfileirado pelo
                        // próprio WebSocket; consumidores locais (USB/Wi-Fi) acompanham.
                        c.send(ByteBuffer.wrap(frame))
                    } catch (_: Exception) {}
                }
            }
        }

        fun broadcastJson(text: String) {
            synchronized(consumers) {
                val it = consumers.iterator()
                while (it.hasNext()) {
                    val c = it.next()
                    if (!c.isOpen) { it.remove(); continue }
                    try { c.send(text) } catch (_: Exception) {}
                }
            }
        }

        override fun onOpen(conn: WebSocket, handshake: ClientHandshake) {
            if (sessionTerminated) { conn.close(); return }
            val uri = handshake.resourceDescriptor ?: ""
            if (uri.contains("role=producer")) {
                producer = conn
                // Re-sincroniza a contagem de consumidores na página do produtor.
                // Necessário quando o cliente conecta antes da página carregar.
                notifyConsumers()
            } else {
                synchronized(consumers) { consumers.add(conn) }
                // Identifica/emparelha com o cliente e envia o estado atual
                // (incluindo resolução e FPS reais do smartphone).
                val hello = JSONObject().apply {
                    put("type", "server_hello")
                    put("app", "Camcore Server")
                    put("protocol", 2)
                    put("version", "1.16")
                    put("deviceName", android.os.Build.MODEL ?: "Android")
                    put("producerConnected", producer?.isOpen == true)
                }
                try { conn.send(hello.toString()) } catch (_: Exception) {}
                val json = buildNativeStatusJson()
                if (json != null) { try { conn.send(json) } catch (_: Exception) {} }
                notifyConsumers()
            }
        }

        override fun onClose(conn: WebSocket, code: Int, reason: String, remote: Boolean) {
            if (conn == producer) producer = null
            synchronized(consumers) { consumers.remove(conn) }
            notifyConsumers()
        }

        override fun onMessage(conn: WebSocket, message: String) {
            val json = try { JSONObject(message) } catch (_: Exception) { null }
            val msgType = json?.optString("type") ?: ""
            if (msgType == "shutdown_session") {
                synchronized(consumers) { consumers.forEach { try { it.send(message) } catch (_: Exception) {} } }
                terminateEverything()
                return
            }
            if (conn == producer) {
                synchronized(consumers) { consumers.forEach { try { it.send(message) } catch (_: Exception) {} } }
            } else {
                if (msgType == "control" && json != null) {
                    handleConsumerControl(json)
                } else {
                    try { producer?.send(message) } catch (_: Exception) {}
                }
            }
        }

        override fun onMessage(conn: WebSocket, message: ByteBuffer) {
            if (conn == producer && !sessionTerminated) {
                synchronized(consumers) {
                    consumers.forEach {
                        try {
                            message.rewind()
                            it.send(message)
                        } catch (_: Exception) {}
                    }
                }
            }
        }

        override fun onError(conn: WebSocket?, ex: Exception) {}
        override fun onStart() {}

        private fun notifyConsumers() {
            val count = consumerCount()
            runOnUiThread {
                if (!sessionTerminated) {
                    webView.evaluateJavascript("window.camcoreConsumersChanged && window.camcoreConsumersChanged($count);", null)
                }
            }
        }
    }
}
