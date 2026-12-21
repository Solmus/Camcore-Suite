package com.camcore.client

import android.annotation.SuppressLint
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.WindowManager
import android.webkit.ConsoleMessage
import android.webkit.JavascriptInterface
import android.webkit.PermissionRequest
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.appcompat.app.AppCompatActivity
import org.json.JSONArray
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.system.exitProcess

/**
 * Camcore Client V1.13 - Android
 *
 * Cliente (consumidor) do Camcore Suite. Reaproveita a interface e o protocolo
 * do cliente Linux:
 *  - Descoberta UDP na porta 8766 (feita aqui, na camada nativa)
 *  - Conexão WebSocket na porta 8765, mídia e controles (client-shim.js)
 */
class MainActivity : AppCompatActivity() {

    private lateinit var webView: WebView
    private var multicastLock: WifiManager.MulticastLock? = null

    private val discoveryRunning = AtomicBoolean(false)
    private var discoverySocket: DatagramSocket? = null
    private var discoveryThread: Thread? = null
    private val discoveryDevices = ConcurrentHashMap<String, DeviceInfo>()
    @Volatile private var lastDevicesPush = 0L
    @Volatile private var discoveryTarget: String? = null

    private val wsPort = 8765
    private val discoveryPort = 8766

    private data class DeviceInfo(
        val id: String,
        val name: String,
        val ip: String,
        val port: Int,
        val transport: String,
        val version: Any?,
        val lastSeen: Long
    )

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        webView = WebView(this)
        webView.setBackgroundColor(Color.BLACK)
        setContentView(webView)

        setupWebView()
        webView.loadUrl("file:///android_asset/index.html")
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun setupWebView() {
        val settings = webView.settings
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.databaseEnabled = true
        settings.mediaPlaybackRequiresUserGesture = false
        settings.allowFileAccess = true
        settings.loadWithOverviewMode = true
        settings.useWideViewPort = true
        settings.cacheMode = WebSettings.LOAD_DEFAULT
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP) {
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
        }

        webView.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) {
                runOnUiThread { request.grant(request.resources) }
            }

            override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                Log.d("CamcoreClient", "${message.message()} (${message.sourceId()}:${message.lineNumber()})")
                return true
            }
        }

        webView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                val uri = request?.url ?: return false
                val scheme = uri.scheme?.lowercase() ?: ""
                if (scheme == "http" || scheme == "https") {
                    openExternalUrl(uri)
                    return true
                }
                return scheme != "file"
            }

            @Deprecated("Deprecated in Java")
            override fun shouldOverrideUrlLoading(view: WebView?, url: String?): Boolean {
                val uri = Uri.parse(url ?: return false)
                val scheme = uri.scheme?.lowercase() ?: ""
                if (scheme == "http" || scheme == "https") {
                    openExternalUrl(uri)
                    return true
                }
                return scheme != "file"
            }
        }

        webView.addJavascriptInterface(AndroidBridge(), "AndroidCamcoreClientBridge")
    }

    private fun openExternalUrl(uri: Uri) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, uri))
        } catch (e: Exception) {
            Log.w("CamcoreClient", "Nao foi possivel abrir link: ${e.message}")
        }
    }

    /* ------------------------------------------------------------------ */
    /* Descoberta UDP (mesmo protocolo do cliente Linux)                   */
    /* ------------------------------------------------------------------ */

    private fun startDiscovery() {
        if (discoveryRunning.get()) return
        discoveryRunning.set(true)
        acquireMulticastLock()
        discoveryThread = Thread({
            try {
                DatagramSocket(null).use { socket ->
                    socket.reuseAddress = true
                    socket.broadcast = true
                    socket.bind(InetSocketAddress(0))
                    socket.soTimeout = 1000
                    discoverySocket = socket

                    val buffer = ByteArray(2048)
                    var lastSend = 0L
                    var lastPrune = System.currentTimeMillis()

                    while (discoveryRunning.get()) {
                        val now = System.currentTimeMillis()
                        if (now - lastSend >= 2000) {
                            sendDiscovery(socket)
                            lastSend = now
                        }
                        try {
                            val packet = DatagramPacket(buffer, buffer.size)
                            socket.receive(packet)
                            handleOffer(packet)
                        } catch (_: SocketTimeoutException) {
                        } catch (_: Exception) {
                            if (!discoveryRunning.get()) break
                        }

                        if (now - lastPrune >= 5000) {
                            lastPrune = now
                            pruneDevices()
                        }
                    }
                }
            } catch (e: Exception) {
                Log.w("CamcoreClient", "Descoberta UDP encerrada: ${e.message}")
            } finally {
                discoverySocket = null
                discoveryRunning.set(false)
            }
        }, "camcore-client-discovery").apply {
            isDaemon = true
            start()
        }
    }

    private fun stopDiscovery() {
        discoveryRunning.set(false)
        try { discoverySocket?.close() } catch (_: Exception) {}
        discoverySocket = null
        try { discoveryThread?.interrupt() } catch (_: Exception) {}
        discoveryThread = null
        releaseMulticastLock()
    }

    private fun sendDiscovery(socket: DatagramSocket) {
        val message = JSONObject().apply {
            put("magic", "camcore")
            put("type", "discover")
            put("version", 2)
            put("host", Build.MODEL ?: "Android")
            put("port", wsPort)
        }.toString().toByteArray(Charsets.UTF_8)

        val targets = LinkedHashSet<String>()
        targets.add("255.255.255.255")
        try {
            val interfaces = NetworkInterface.getNetworkInterfaces()
            while (interfaces != null && interfaces.hasMoreElements()) {
                val iface = interfaces.nextElement()
                if (!iface.isUp || iface.isLoopback) continue
                for (interfaceAddress in iface.interfaceAddresses) {
                    val address = interfaceAddress.address
                    if (address is Inet4Address && !address.isLoopbackAddress) {
                        val host = address.hostAddress ?: continue
                        targets.add(host)
                        interfaceAddress.broadcast?.hostAddress?.let { targets.add(it) }
                    }
                }
            }
        } catch (_: Exception) {}

        // Faixas comuns de tethering USB / hotspot Android.
        listOf("192.168.42.129", "192.168.42.1", "192.168.43.1", "192.168.137.1", "10.42.0.1")
            .forEach { targets.add(it) }

        discoveryTarget?.let { targets.add(it) }

        for (ip in targets) {
            try {
                val address = InetAddress.getByName(ip)
                val packet = DatagramPacket(message, message.size, address, discoveryPort)
                socket.send(packet)
            } catch (_: Exception) {}
        }
    }

    private fun handleOffer(packet: DatagramPacket) {
        val raw = String(packet.data, 0, packet.length, Charsets.UTF_8)
        val msg = try { JSONObject(raw) } catch (_: Exception) { return }
        if (msg.optString("magic") != "camcore") return
        if (msg.optString("type") != "offer") return

        val rawIp = msg.optString("ip").ifBlank { packet.address?.hostAddress ?: return }
        val ip = if (rawIp.startsWith("::ffff:")) rawIp.substring(7) else rawIp
        if (ip.isBlank()) return
        val port = msg.optInt("port", wsPort).let { if (it > 0) it else wsPort }
        val deviceId = msg.optString("deviceId").ifBlank { "$ip:$port" }
        val name = msg.optString("name").ifBlank { "Android ($ip)" }
        val id = "wifi:$deviceId"
        val now = System.currentTimeMillis()

        discoveryDevices[id] = DeviceInfo(
            id = id,
            name = name,
            ip = ip,
            port = port,
            transport = "wifi",
            version = if (msg.has("version")) msg.opt("version") else null,
            lastSeen = now
        )

        if (now - lastDevicesPush >= 200) {
            pushDevices()
        }
    }

    private fun pruneDevices() {
        val now = System.currentTimeMillis()
        var changed = false
        for ((id, device) in discoveryDevices) {
            if (now - device.lastSeen > 15000) {
                discoveryDevices.remove(id)
                changed = true
            }
        }
        if (changed) pushDevices()
    }

    private fun pushDevices() {
        lastDevicesPush = System.currentTimeMillis()
        val array = JSONArray()
        val list = discoveryDevices.values.sortedByDescending { it.lastSeen }
        for (device in list) {
            array.put(JSONObject().apply {
                put("id", device.id)
                put("name", device.name)
                put("ip", device.ip)
                put("port", device.port)
                put("transport", device.transport)
                put("lastSeen", device.lastSeen)
                if (device.version != null) put("version", device.version) else put("version", JSONObject.NULL)
            })
        }
        val payload = JSONObject.quote(array.toString())
        runOnUiThread {
            if (isFinishing || isDestroyed) return@runOnUiThread
            webView.evaluateJavascript(
                "window.camcoreNativeDevices && window.camcoreNativeDevices($payload);",
                null
            )
        }
    }

    private fun acquireMulticastLock() {
        try {
            val wm = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
            if (multicastLock == null) {
                multicastLock = wm.createMulticastLock("camcore-client-discovery").apply {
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

    /* ------------------------------------------------------------------ */
    /* Informações locais                                                  */
    /* ------------------------------------------------------------------ */

    private fun getLocalInfoJson(): String {
        val ips = JSONArray()
        try {
            val interfaces = NetworkInterface.getNetworkInterfaces()
            while (interfaces != null && interfaces.hasMoreElements()) {
                val iface = interfaces.nextElement()
                if (!iface.isUp) continue
                for (address in iface.inetAddresses) {
                    if (address.isLoopbackAddress) continue
                    val host = address.hostAddress ?: continue
                    val family = if (address is Inet4Address) "IPv4" else "IPv6"
                    val prefix = iface.interfaceAddresses
                        .firstOrNull { it.address == address }
                        ?.networkPrefixLength?.toInt() ?: 0
                    ips.put(JSONObject().apply {
                        put("name", iface.name)
                        put("address", host.substringBefore('%'))
                        put("family", family)
                        put("netmask", if (address is Inet4Address) prefixToNetmask(prefix) else "")
                    })
                }
            }
        } catch (_: Exception) {}

        return JSONObject().apply {
            put("ips", ips)
            put("wsPort", wsPort)
            put("discoveryPort", discoveryPort)
            put("hostname", Build.MODEL ?: "Android")
        }.toString()
    }

    private fun prefixToNetmask(prefix: Int): String {
        val mask = if (prefix <= 0) 0L else if (prefix >= 32) 0xFFFFFFFFL else (0xFFFFFFFFL shl (32 - prefix)) and 0xFFFFFFFFL
        return listOf(
            (mask ushr 24) and 0xFF,
            (mask ushr 16) and 0xFF,
            (mask ushr 8) and 0xFF,
            mask and 0xFF
        ).joinToString(".")
    }

    override fun onDestroy() {
        stopDiscovery()
        try {
            webView.removeJavascriptInterface("AndroidCamcoreClientBridge")
            webView.destroy()
        } catch (_: Exception) {}
        super.onDestroy()
    }

    /* ------------------------------------------------------------------ */
    /* Ponte JavaScript                                                    */
    /* ------------------------------------------------------------------ */

    inner class AndroidBridge {
        @JavascriptInterface
        fun getLocalInfo(): String = getLocalInfoJson()

        @JavascriptInterface
        fun startDiscovery() {
            startDiscovery()
        }

        @JavascriptInterface
        fun refreshDiscovery() {
            val socket = discoverySocket
            if (socket != null && discoveryRunning.get()) {
                Thread { try { sendDiscovery(socket) } catch (_: Exception) {} }.start()
            }
        }

        @JavascriptInterface
        fun setDiscoveryTarget(ip: String?) {
            discoveryTarget = ip?.trim()?.takeIf { it.isNotEmpty() && it != "127.0.0.1" }
        }

        @JavascriptInterface
        fun openExternal(url: String) {
            val uri = Uri.parse(url)
            val scheme = uri.scheme?.lowercase()
            if (scheme == "http" || scheme == "https") {
                runOnUiThread { openExternalUrl(uri) }
            }
        }

        @JavascriptInterface
        fun closeApp() {
            runOnUiThread {
                stopDiscovery()
                finishAffinity()
                exitProcess(0)
            }
        }
    }
}
