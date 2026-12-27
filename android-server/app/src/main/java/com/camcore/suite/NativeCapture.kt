package com.camcore.suite

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.ImageFormat
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.StreamConfigurationMap
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaRecorder
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES20
import android.opengl.Matrix
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import androidx.core.content.ContextCompat
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Captura nativa do servidor:
 * Camera2 -> SurfaceTexture (OES) -> OpenGL (rotação/flip) -> MediaCodec H.264
 * e AudioRecord PCM16 simultâneo.
 *
 * Roda inteiramente fora da WebView, mantendo o streaming com tela apagada,
 * em segundo plano, split screen e com o app minimizado.
 */
class NativeCapture(
    private val context: Context,
    private val listener: Listener
) {
    interface Listener {
        fun onH264(data: ByteArray, keyframe: Boolean)
        fun onAudio(pcm: ByteArray)
        fun onCaptureState()
    }

    data class Config(
        val resolution: String = "720p",
        val fps: Int = 30,
        val facing: String = "environment",
        val videoEnabled: Boolean = true,
        val audioEnabled: Boolean = true,
        val flipH: Boolean = false,
        val flipV: Boolean = false,
        val autoRotate: Boolean = true
    )

    private data class Size(val width: Int, val height: Int)

    private val prefsLock = Any()
    @Volatile private var config = Config()
    @Volatile private var running = false
    @Volatile private var videoReady = false
    @Volatile private var audioReady = false
    @Volatile private var lastError: String = ""
    @Volatile private var streamWidth = 0
    @Volatile private var streamHeight = 0
    @Volatile private var streamRotation = 0
    @Volatile private var streamLandscape = false
    @Volatile private var streamFps = 30
    @Volatile private var streamResolution = "720p"
    @Volatile private var streamCodec = "h264"
    @Volatile private var framesSent = 0L
    @Volatile private var lastFrameAt = 0L
    @Volatile private var lastAudioAt = 0L
    @Volatile private var audioPackets = 0L

    private val captureThread = HandlerThread("camcore-native-capture").apply { start() }
    private val captureHandler = Handler(captureThread.looper)
    private val cameraManager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager

    private var cameraDevice: CameraDevice? = null
    private var captureSession: CameraCaptureSession? = null
    private var cameraSurfaceTexture: SurfaceTexture? = null
    private var cameraSurface: Surface? = null
    private var encoder: MediaCodec? = null
    private var encoderSurface: Surface? = null
    private var eglDisplay: EGLDisplay = EGL14.EGL_NO_DISPLAY
    private var eglContext: EGLContext = EGL14.EGL_NO_CONTEXT
    private var eglSurface: EGLSurface = EGL14.EGL_NO_SURFACE
    private var eglConfig: EGLConfig? = null
    private var texId = 0
    private var program = 0
    private var aPositionLoc = -1
    private var aTexCoordLoc = -1
    private var uTexMatrixLoc = -1
    private var uMvpLoc = -1
    private var uTextureLoc = -1
    private val texMatrix = FloatArray(16)
    private val mvpMatrix = FloatArray(16)
    private val flipMatrix = FloatArray(16)
    private var configBytes: ByteArray = ByteArray(0)
    private var captureSize = Size(1280, 720)
    private var targetSize = Size(1280, 720)
    private var sensorOrientation = 90
    private var lensFacing = CameraCharacteristics.LENS_FACING_BACK
    private var generation = 0
    private var rendering = false
    @Volatile private var previewEnabled = true
    private var previewSurface: Surface? = null
    private var previewWidth = 0
    private var previewHeight = 0
    private var previewEglSurface: EGLSurface = EGL14.EGL_NO_SURFACE
    private var quadBuffer: java.nio.FloatBuffer? = null
    private var texBuffer: java.nio.FloatBuffer? = null
    private var texMatrixLogged = false
    private var lastOrientationCheckAt = 0L
    private var aeFpsRange: android.util.Range<Int>? = null

    private var audioThread: AudioThread? = null
    private val statusLock = Any()

    private fun cameraStateCallbackFor(gen: Int) = object : CameraDevice.StateCallback() {
        override fun onOpened(camera: CameraDevice) {
            if (gen != generation || !running || !config.videoEnabled) {
                camera.close()
                return
            }
            cameraDevice = camera
            startEncoderAndSession(camera)
        }

        override fun onDisconnected(camera: CameraDevice) {
            if (cameraDevice === camera) cameraDevice = null
            camera.close()
            Log.w(TAG, "camera disconnected gen=$gen current=$generation")
            if (gen == generation && running && config.videoEnabled) {
                videoReady = false
                lastError = "Câmera desconectada"
                notifyState()
                scheduleRestart()
            }
        }

        override fun onError(camera: CameraDevice, error: Int) {
            if (cameraDevice === camera) cameraDevice = null
            camera.close()
            Log.w(TAG, "camera error code=$error gen=$gen current=$generation")
            if (gen == generation && running && config.videoEnabled) {
                videoReady = false
                lastError = "Erro Camera2 ($error)"
                notifyState()
                scheduleRestart()
            }
        }
    }

    fun start(newConfig: Config) {
        val old: Config
        synchronized(prefsLock) {
            old = config
            config = newConfig
        }
        val wasRunning = running
        running = true
        val videoSame = old.videoEnabled == newConfig.videoEnabled &&
            old.resolution == newConfig.resolution &&
            old.fps == newConfig.fps &&
            old.facing == newConfig.facing
        if (newConfig.videoEnabled) {
            if (!wasRunning || !videoSame) scheduleRestart()
        } else {
            captureHandler.post { releaseVideo() }
        }
        if (newConfig.audioEnabled) startAudio() else stopAudio()
        if (!wasRunning) notifyState()
    }

    fun stop() {
        synchronized(prefsLock) {
            running = false
        }
        stopAudio()
        captureHandler.post { releaseVideo() }
        videoReady = false
        lastError = ""
        notifyState()
    }

    @Suppress("unused")
    fun release() {
        try { stop() } catch (_: Exception) {}
        try { captureThread.quitSafely() } catch (_: Exception) {}
    }

    fun update(
        videoEnabled: Boolean? = null,
        audioEnabled: Boolean? = null,
        flipH: Boolean? = null,
        flipV: Boolean? = null,
        autoRotate: Boolean? = null,
        resolution: String? = null,
        fps: Int? = null,
        facing: String? = null
    ) {
        val old: Config
        val next: Config
        synchronized(prefsLock) {
            old = config
            next = old.copy(
                videoEnabled = videoEnabled ?: old.videoEnabled,
                audioEnabled = audioEnabled ?: old.audioEnabled,
                flipH = flipH ?: old.flipH,
                flipV = flipV ?: old.flipV,
                autoRotate = autoRotate ?: old.autoRotate,
                resolution = resolution ?: old.resolution,
                fps = (fps ?: old.fps).coerceIn(1, 60),
                facing = facing ?: old.facing
            )
            config = next
        }

        val needVideoRestart = old.videoEnabled != next.videoEnabled ||
            old.resolution != next.resolution ||
            old.fps != next.fps ||
            old.facing != next.facing
        val needFlipUpdate = old.flipH != next.flipH || old.flipV != next.flipV ||
            old.autoRotate != next.autoRotate

        if (!running) return

        if (needVideoRestart) {
            if (next.videoEnabled) {
                scheduleRestart()
            } else {
                captureHandler.post { releaseVideo() }
                videoReady = false
                notifyState()
            }
        } else if (needFlipUpdate) {
            captureHandler.post {
                // A orientação pode mudar ao alternar autoRotate.
                if (old.autoRotate != next.autoRotate) {
                    scheduleRestart()
                }
            }
        }

        if (old.audioEnabled != next.audioEnabled) {
            if (next.audioEnabled) startAudio() else stopAudio()
        }
    }

    fun refreshOrientation() {
        if (!running) return
        val cfg = config
        val desiredDisplay = effectiveDisplayRotation(cfg)
        val desiredLandscape = desiredDisplay == 90 || desiredDisplay == 270
        if (desiredLandscape != streamLandscape) {
            scheduleRestart()
            return
        }
        val desiredRotation = manualRotationFor(lensFacing, desiredDisplay)
        if (desiredRotation != streamRotation) {
            scheduleRestart()
        }
    }

    fun applyRemoteControl(cmd: JSONObject) {
        when (cmd.optString("action")) {
            "resolution" -> update(resolution = cmd.optString("value", config.resolution))
            "fps" -> update(fps = cmd.optInt("value", config.fps))
            "switch_camera" -> {
                val cfg = config
                update(facing = if (cfg.facing == "environment") "user" else "environment")
            }
            "toggle_video" -> update(videoEnabled = !config.videoEnabled)
            "toggle_audio" -> update(audioEnabled = !config.audioEnabled)
            "flip_h" -> update(flipH = cmd.optBoolean("value", true))
            "flip_v" -> update(flipV = cmd.optBoolean("value", true))
            "auto_rotate" -> update(autoRotate = cmd.optBoolean("value", true))
            "autofocus" -> triggerAutoFocus()
        }
    }

    fun getConfig(): Config = config

    fun setPreviewEnabled(enabled: Boolean) {
        previewEnabled = enabled
    }

    fun setPreviewSurface(surface: Surface?, width: Int, height: Int) {
        captureHandler.post {
            val surfaceChanged = previewSurface !== surface
            previewSurface = surface
            if (width > 0 && height > 0) {
                previewWidth = width
                previewHeight = height
            }
            if (surfaceChanged && running && config.videoEnabled) {
                scheduleRestart()
            }
        }
    }

    fun getStatus(): JSONObject = synchronized(statusLock) {
        JSONObject().apply {
            put("codec", streamCodec)
            put("cameraReady", videoReady || audioReady)
            put("videoReady", videoReady)
            put("audioReady", audioReady)
            put("width", streamWidth)
            put("height", streamHeight)
            put("rotation", streamRotation)
            put("fps", streamFps)
            put("framesSent", framesSent)
            put("audioPackets", audioPackets)
            put("lastFrameAgeMs", if (lastFrameAt > 0) android.os.SystemClock.elapsedRealtime() - lastFrameAt else -1L)
            put("lastAudioAgeMs", if (lastAudioAt > 0) android.os.SystemClock.elapsedRealtime() - lastAudioAt else -1L)
            put("error", lastError)
            put("videoEnabled", config.videoEnabled)
            put("audioEnabled", config.audioEnabled)
            put("resolution", streamResolution)
            put("requestedResolution", config.resolution)
            put("requestedFps", config.fps)
            put("facing", config.facing)
        }
    }

    private fun notifyState() {
        try { listener.onCaptureState() } catch (_: Exception) {}
    }

    private fun scheduleRestart() {
        captureHandler.post {
            if (!running) return@post
            releaseVideo()
            val cfg = config
            if (!cfg.videoEnabled) {
                videoReady = false
                notifyState()
                return@post
            }
            val gen = ++generation
            captureHandler.postDelayed({
                if (gen == generation && running && config.videoEnabled) {
                    startVideo(gen, config)
                }
            }, 350L)
        }
    }

    private fun currentDisplayRotationDegrees(): Int {
        return try {
            val wm = context.getSystemService(Context.WINDOW_SERVICE) as android.view.WindowManager
            @Suppress("DEPRECATION")
            val rotation = wm.defaultDisplay.rotation
            when (rotation) {
                Surface.ROTATION_90 -> 90
                Surface.ROTATION_180 -> 180
                Surface.ROTATION_270 -> 270
                else -> 0
            }
        } catch (_: Exception) {
            0
        }
    }

    private fun effectiveDisplayRotation(cfg: Config): Int {
        if (!cfg.autoRotate) return 0
        return currentDisplayRotationDegrees()
    }

    /*
     * O SurfaceTexture do Camera2 já entrega a matriz de transformação que
     * corrige a orientação do sensor (e o espelhamento da câmera frontal).
     * Aqui calculamos apenas a rotação extra, em graus no sentido horário,
     * necessária para acompanhar a rotação atual da tela.
     */
    private fun manualRotationFor(facing: Int, displayRotation: Int): Int {
        val d = ((displayRotation % 360) + 360) % 360
        // A matriz do SurfaceTexture já aplica a orientação do sensor (90° na
        // traseira, 270° na frontal) e o espelhamento. Resta compensar a tela:
        // a frontal tem o sensor montado ao contrário, então o sinal inverte.
        return if (facing == CameraCharacteristics.LENS_FACING_FRONT) {
            d
        } else {
            (360 - d) % 360
        }
    }

    private fun desiredSizeFor(resolution: String): Size {
        return when (resolution) {
            "480p" -> Size(854, 480)
            "720p" -> Size(1280, 720)
            "1080p" -> Size(1920, 1080)
            "2k" -> Size(2560, 1440)
            "4k" -> Size(3840, 2160)
            else -> Size(1280, 720)
        }
    }

    // Rotulo padronizado da resolucao realmente capturada/entregue pelo aparelho.
    private fun resolutionLabelFor(size: Size): String {
        val maxSide = maxOf(size.width, size.height)
        return when {
            maxSide >= 3000 -> "4k"
            maxSide >= 2000 -> "2k"
            maxSide >= 1600 -> "1080p"
            maxSide >= 1000 -> "720p"
            else -> "480p"
        }
    }

    // Reconhece o FPS efetivamente suportado pela camera do smartphone.
    // Retorna o FPS real e a faixa AE compativel para o CaptureRequest.
    private fun resolveFpsRange(
        chars: CameraCharacteristics,
        requested: Int
    ): Pair<Int, android.util.Range<Int>?> {
        val wanted = requested.coerceIn(1, 60)
        val ranges = try {
            chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)?.toList()
        } catch (_: Exception) {
            null
        }
        if (ranges.isNullOrEmpty()) return Pair(wanted, null)
        var best: android.util.Range<Int>? = null
        var bestScore = Int.MAX_VALUE
        for (range in ranges) {
            val lower = range.lower
            val upper = range.upper
            if (lower <= 0 || upper <= 0) continue
            val contains = wanted in lower..upper
            val score = Math.abs(upper - wanted) * 10 +
                (if (contains) 0 else 1000) +
                (upper - lower)
            if (score < bestScore) {
                bestScore = score
                best = range
            }
        }
        val range = best ?: return Pair(wanted, null)
        val effective = when {
            wanted < range.lower -> range.upper
            wanted > range.upper -> range.upper
            else -> wanted
        }.coerceIn(1, 60)
        return Pair(effective, range)
    }

    private fun findCameraId(facing: String): String? {
        val wantFront = facing == "user"
        val ids = try { cameraManager.cameraIdList } catch (_: Exception) { emptyArray() }
        var fallback: String? = null
        for (id in ids) {
            val chars = try { cameraManager.getCameraCharacteristics(id) } catch (_: Exception) { continue }
            val facingInt = chars.get(CameraCharacteristics.LENS_FACING) ?: continue
            if (fallback == null) fallback = id
            if (wantFront && facingInt == CameraCharacteristics.LENS_FACING_FRONT) return id
            if (!wantFront && facingInt == CameraCharacteristics.LENS_FACING_BACK) return id
        }
        return fallback
    }

    private fun chooseCaptureSize(map: StreamConfigurationMap, desired: Size): Size {
        val sizes = try {
            map.getOutputSizes(SurfaceTexture::class.java)?.toList()
                ?: map.getOutputSizes(ImageFormat.PRIVATE)?.toList()
                ?: emptyList()
        } catch (_: Exception) {
            emptyList()
        }
        if (sizes.isEmpty()) return desired
        val desiredAspect = desired.width.toDouble() / desired.height.toDouble()
        var best: Size? = null
        var bestScore = Double.MAX_VALUE
        for (s in sizes) {
            val sw = s.width
            val sh = s.height
            if (sw <= 0 || sh <= 0) continue
            // Limita o tamanho de captura ao necessário para evitar 4K/8K.
            if (sw > maxOf(desired.width, 1920) * 2 || sh > maxOf(desired.height, 1080) * 2) continue
            val aspect = if (sw >= sh) sw.toDouble() / sh.toDouble() else sh.toDouble() / sw.toDouble()
            val aspectPenalty = Math.abs(aspect - desiredAspect) * 100.0
            val sizePenalty = (Math.abs(sw - desired.width) + Math.abs(sh - desired.height)) / 100.0
            val score = aspectPenalty + sizePenalty
            if (score < bestScore) {
                bestScore = score
                best = Size(sw, sh)
            }
        }
        return best ?: desired
    }

    private fun startVideo(gen: Int, cfg: Config) {
        val cameraId = findCameraId(cfg.facing)
        if (cameraId == null) {
            lastError = "Nenhuma câmera disponível"
            notifyState()
            return
        }
        val chars = try { cameraManager.getCameraCharacteristics(cameraId) } catch (e: Exception) {
            lastError = "Falha ao ler câmera: ${e.message}"
            notifyState()
            return
        }
        lensFacing = chars.get(CameraCharacteristics.LENS_FACING)
            ?: CameraCharacteristics.LENS_FACING_BACK
        sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        val desired = desiredSizeFor(cfg.resolution)
        captureSize = if (map != null) chooseCaptureSize(map, desired) else desired
        val capW = maxOf(captureSize.width, captureSize.height)
        val capH = minOf(captureSize.width, captureSize.height)
        val (effectiveFps, fpsRange) = resolveFpsRange(chars, cfg.fps)
        aeFpsRange = fpsRange
        val displayRotation = effectiveDisplayRotation(cfg)
        val rotation = manualRotationFor(lensFacing, displayRotation)
        val landscape = displayRotation == 90 || displayRotation == 270
        // O encoder usa o tamanho já orientado e a resolução real da câmera.
        targetSize = if (landscape) Size(capW, capH) else Size(capH, capW)
        Log.d(TAG, "startVideo gen=$gen facing=${cfg.facing} sensor=$sensorOrientation display=$displayRotation rotation=$rotation capture=${captureSize.width}x${captureSize.height} target=${targetSize.width}x${targetSize.height} fps=$effectiveFps range=$fpsRange preview=${previewSurface != null}")
        streamWidth = targetSize.width
        streamHeight = targetSize.height
        streamRotation = rotation
        streamLandscape = landscape
        streamFps = effectiveFps
        streamResolution = resolutionLabelFor(targetSize)
        configBytes = ByteArray(0)

        if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) !=
            PackageManager.PERMISSION_GRANTED) {
            lastError = "Permissão de câmera não concedida"
            notifyState()
            return
        }

        // 1) Cria e configura o encoder H.264.
        val bitrate = calculateBitrate(targetSize.width, targetSize.height, effectiveFps)
        val caps = probeEncoderCaps()
        var codec = configureEncoder(gen, targetSize, effectiveFps, bitrate, caps, caps.highProfile)
        if (codec == null && caps.highProfile) {
            // Fallback para Baseline caso o encoder do aparelho rejeite High.
            codec = configureEncoder(gen, targetSize, effectiveFps, bitrate, caps, false)
        }
        if (codec == null) {
            lastError = lastEncoderError.ifEmpty { "Falha ao configurar H.264" }
            encoder = null
            encoderSurface = null
            notifyState()
            return
        }
        encoder = codec

        // 2) EGL + OpenGL + SurfaceTexture para receber a câmera e enviar ao encoder.
        if (!setupEglAndTexture(gen)) {
            releaseVideo()
            notifyState()
            return
        }

        // 3) Abre a câmera e cria a sessão de captura.
        try {
            cameraManager.openCamera(cameraId, cameraStateCallbackFor(gen), captureHandler)
        } catch (e: Exception) {
            lastError = "Falha ao abrir câmera: ${e.message}"
            releaseVideo()
            notifyState()
        }
    }

    private fun setupEglAndTexture(gen: Int): Boolean {
        try {
            eglDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
            if (eglDisplay == EGL14.EGL_NO_DISPLAY) {
                lastError = "EGL sem display"
                return false
            }
            val version = IntArray(2)
            if (!EGL14.eglInitialize(eglDisplay, version, 0, version, 1)) {
                lastError = "Falha ao iniciar EGL"
                return false
            }
            val configAttribs = intArrayOf(
                EGL14.EGL_RED_SIZE, 8,
                EGL14.EGL_GREEN_SIZE, 8,
                EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_ALPHA_SIZE, 8,
                EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
                EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT,
                EGL14.EGL_NONE
            )
            val configs = arrayOfNulls<EGLConfig>(1)
            val numConfigs = IntArray(1)
            if (!EGL14.eglChooseConfig(eglDisplay, configAttribs, 0, configs, 0, 1, numConfigs, 0) ||
                numConfigs[0] <= 0 || configs[0] == null) {
                lastError = "EGL sem configuração compatível"
                return false
            }
            eglConfig = configs[0]
            val contextAttribs = intArrayOf(
                EGL14.EGL_CONTEXT_CLIENT_VERSION, 2,
                EGL14.EGL_NONE
            )
            eglContext = EGL14.eglCreateContext(
                eglDisplay, eglConfig, EGL14.EGL_NO_CONTEXT, contextAttribs, 0
            )
            if (eglContext == EGL14.EGL_NO_CONTEXT) {
                lastError = "Falha ao criar contexto EGL"
                return false
            }
            val surfaceAttribs = intArrayOf(EGL14.EGL_NONE)
            eglSurface = EGL14.eglCreateWindowSurface(
                eglDisplay, eglConfig, encoderSurface, surfaceAttribs, 0
            )
            if (eglSurface == EGL14.EGL_NO_SURFACE) {
                lastError = "Falha ao criar superfície EGL"
                return false
            }
            if (!EGL14.eglMakeCurrent(eglDisplay, eglSurface, eglSurface, eglContext)) {
                lastError = "Falha ao ativar contexto EGL"
                return false
            }

            program = buildProgram()
            aPositionLoc = GLES20.glGetAttribLocation(program, "aPosition")
            aTexCoordLoc = GLES20.glGetAttribLocation(program, "aTexCoord")
            uTexMatrixLoc = GLES20.glGetUniformLocation(program, "uTexMatrix")
            uMvpLoc = GLES20.glGetUniformLocation(program, "uMvp")
            uTextureLoc = GLES20.glGetUniformLocation(program, "sTexture")
            if (program == 0 || aPositionLoc < 0 || aTexCoordLoc < 0) {
                lastError = "Falha ao compilar shader OpenGL"
                return false
            }

            val tex = IntArray(1)
            GLES20.glGenTextures(1, tex, 0)
            texId = tex[0]
            GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, texId)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)

            val quad = floatArrayOf(-1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f)
            val texCoords = floatArrayOf(0f, 0f, 1f, 0f, 0f, 1f, 1f, 1f)
            quadBuffer = ByteBuffer.allocateDirect(quad.size * 4)
                .order(ByteOrder.nativeOrder()).asFloatBuffer().apply { put(quad); position(0) }
            texBuffer = ByteBuffer.allocateDirect(texCoords.size * 4)
                .order(ByteOrder.nativeOrder()).asFloatBuffer().apply { put(texCoords); position(0) }

            previewEglSurface = EGL14.EGL_NO_SURFACE
            val ps = previewSurface
            if (ps != null) {
                try {
                    previewEglSurface = EGL14.eglCreateWindowSurface(
                        eglDisplay, eglConfig, ps, intArrayOf(EGL14.EGL_NONE), 0
                    )
                    Log.d(TAG, "preview EGL surface created ${previewWidth}x${previewHeight}")
                } catch (_: Exception) {
                    previewEglSurface = EGL14.EGL_NO_SURFACE
                }
            }

            val st = SurfaceTexture(texId)
            st.setDefaultBufferSize(captureSize.width, captureSize.height)
            cameraSurfaceTexture = st
            cameraSurface = Surface(st)
            st.setOnFrameAvailableListener({
                if (gen == generation && running && config.videoEnabled) {
                    onCameraFrame()
                }
            }, captureHandler)
            rendering = true
            texMatrixLogged = false
            return true
        } catch (e: Exception) {
            lastError = "Erro EGL/OpenGL: ${e.message}"
            return false
        }
    }

    private fun buildProgram(): Int {
        val vertexSrc = """
            attribute vec4 aPosition;
            attribute vec2 aTexCoord;
            uniform mat4 uTexMatrix;
            uniform mat4 uMvp;
            varying vec2 vTexCoord;
            void main() {
                gl_Position = uMvp * aPosition;
                vTexCoord = (uTexMatrix * vec4(aTexCoord, 0.0, 1.0)).xy;
            }
        """.trimIndent()
        val fragmentSrc = """
            #extension GL_OES_EGL_image_external : require
            precision mediump float;
            varying vec2 vTexCoord;
            uniform samplerExternalOES sTexture;
            void main() {
                gl_FragColor = texture2D(sTexture, vTexCoord);
            }
        """.trimIndent()
        val vs = compileShader(GLES20.GL_VERTEX_SHADER, vertexSrc)
        val fs = compileShader(GLES20.GL_FRAGMENT_SHADER, fragmentSrc)
        if (vs == 0 || fs == 0) return 0
        val p = GLES20.glCreateProgram()
        GLES20.glAttachShader(p, vs)
        GLES20.glAttachShader(p, fs)
        GLES20.glLinkProgram(p)
        val link = IntArray(1)
        GLES20.glGetProgramiv(p, GLES20.GL_LINK_STATUS, link, 0)
        GLES20.glDeleteShader(vs)
        GLES20.glDeleteShader(fs)
        if (link[0] == 0) {
            val log = GLES20.glGetProgramInfoLog(p)
            lastError = "Link shader: $log"
            GLES20.glDeleteProgram(p)
            return 0
        }
        return p
    }

    private fun compileShader(type: Int, src: String): Int {
        val shader = GLES20.glCreateShader(type)
        GLES20.glShaderSource(shader, src)
        GLES20.glCompileShader(shader)
        val ok = IntArray(1)
        GLES20.glGetShaderiv(shader, GLES20.GL_COMPILE_STATUS, ok, 0)
        if (ok[0] == 0) {
            val log = GLES20.glGetShaderInfoLog(shader)
            lastError = "Compile shader: $log"
            GLES20.glDeleteShader(shader)
            return 0
        }
        return shader
    }

    private fun startEncoderAndSession(camera: CameraDevice) {
        val st = cameraSurfaceTexture
        val cameraOut = cameraSurface
        if (st == null || cameraOut == null) {
            lastError = "Superfície de câmera indisponível"
            releaseVideo()
            notifyState()
            return
        }
        val gen = generation
        try {
            camera.createCaptureSession(
                listOf(cameraOut),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(session: CameraCaptureSession) {
                        if (gen != generation || !running || !config.videoEnabled) {
                            try { session.close() } catch (_: Exception) {}
                            return
                        }
                        captureSession = session
                        try {
                            val cfg = config
                            val reqBuilder = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD)
                            reqBuilder.addTarget(cameraOut)
                            try {
                                reqBuilder.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                                reqBuilder.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
                                reqBuilder.set(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
                                reqBuilder.set(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_AUTO)
                                reqBuilder.set(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE_OFF)
                            } catch (_: Exception) {}
                            val fps = streamFps.coerceIn(1, 60)
                            try {
                                val range = aeFpsRange ?: android.util.Range(fps, fps)
                                reqBuilder.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, range)
                            } catch (_: Exception) {}
                            session.setRepeatingRequest(reqBuilder.build(), null, captureHandler)
                            videoReady = true
                            lastError = ""
                            notifyState()
                        } catch (e: Exception) {
                            lastError = "Falha ao iniciar captura: ${e.message}"
                            videoReady = false
                            notifyState()
                        }
                    }

                    override fun onConfigureFailed(session: CameraCaptureSession) {
                        lastError = "Sessão de câmera falhou"
                        videoReady = false
                        notifyState()
                    }
                },
                captureHandler
            )
        } catch (e: Exception) {
            lastError = "Falha ao criar sessão: ${e.message}"
            releaseVideo()
            notifyState()
        }
    }

    private fun triggerAutoFocus() {
        val session = captureSession
        val camera = cameraDevice
        if (session == null || camera == null) return
        try {
            val surf = cameraSurface ?: return
            val b = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
            b.addTarget(surf)
            b.set(CaptureRequest.CONTROL_AF_TRIGGER, CaptureRequest.CONTROL_AF_TRIGGER_START)
            b.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
            session.capture(b.build(), null, captureHandler)
            val continuous = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD)
            continuous.addTarget(surf)
            continuous.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
            continuous.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
            continuous.set(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
            continuous.set(CaptureRequest.CONTROL_AWB_MODE, CaptureRequest.CONTROL_AWB_MODE_AUTO)
            session.setRepeatingRequest(continuous.build(), null, captureHandler)
        } catch (_: Exception) {}
    }

    private fun onCameraFrame() {
        val st = cameraSurfaceTexture ?: return
        val codec = encoder ?: return
        try {
            st.updateTexImage()
            st.getTransformMatrix(texMatrix)
            if (!texMatrixLogged) {
                texMatrixLogged = true
                Log.d(TAG, "texMatrix=" + texMatrix.joinToString(prefix="[", postfix="]") { String.format("%.2f", it) })
            }

            val cfg = config
            // Alguns aparelhos não disparam onConfigurationChanged ao alternar
            // direto entre paisagem 90° e 270°; confere periodicamente.
            val now = android.os.SystemClock.uptimeMillis()
            if (now - lastOrientationCheckAt >= 300L) {
                lastOrientationCheckAt = now
                val desiredDisplay = effectiveDisplayRotation(cfg)
                val desiredLandscape = desiredDisplay == 90 || desiredDisplay == 270
                val desiredRotation = manualRotationFor(lensFacing, desiredDisplay)
                if (desiredLandscape != streamLandscape || desiredRotation != streamRotation) {
                    scheduleRestart()
                    return
                }
            }
            val rotation = streamRotation
            val capW = maxOf(captureSize.width, captureSize.height)
            val capH = minOf(captureSize.width, captureSize.height)
            val srcAspect = if (streamLandscape) {
                capW.toFloat() / capH.toFloat()
            } else {
                capH.toFloat() / capW.toFloat()
            }

            val mvp = computeMvp(rotation, cfg)
            val ts = st.timestamp

            // 1) Encoder surface
            renderToSurface(eglSurface, targetSize.width, targetSize.height, srcAspect, mvp, ts)

            // 2) Preview surface (mesma imagem/orientação do stream)
            if (previewEnabled && previewEglSurface != EGL14.EGL_NO_SURFACE && previewWidth > 0 && previewHeight > 0) {
                renderToSurface(previewEglSurface, previewWidth, previewHeight, srcAspect, mvp, ts)
            }
        } catch (e: Exception) {
            lastError = "Erro renderização: ${e.message}"
        }
    }

    private fun computeMvp(rotation: Int, cfg: Config): FloatArray {
        Matrix.setIdentityM(mvpMatrix, 0)
        if (rotation != 0) {
            // Android: rotação positiva é horário; OpenGL usa anti-horário.
            Matrix.rotateM(mvpMatrix, 0, -rotation.toFloat(), 0f, 0f, 1f)
        }
        // A matriz do SurfaceTexture já espelha a câmera frontal. Para uso
        // como webcam o padrão deve ser a imagem "legível" (não espelhada),
        // então o flip_h do usuário é aplicado por cima desse espelhamento.
        val flipH = cfg.flipH xor (lensFacing == CameraCharacteristics.LENS_FACING_FRONT)
        val flipV = cfg.flipV
        if (flipH || flipV) {
            // Espelha no espaço já rotacionado, compensando a orientação do texto.
            if (rotation == 0 || rotation == 180) {
                Matrix.scaleM(mvpMatrix, 0, if (flipH) -1f else 1f, if (flipV) -1f else 1f, 1f)
            } else {
                Matrix.scaleM(mvpMatrix, 0, if (flipV) -1f else 1f, if (flipH) -1f else 1f, 1f)
            }
        }
        return mvpMatrix
    }

    private fun renderToSurface(
        surface: EGLSurface,
        surfaceWidth: Int,
        surfaceHeight: Int,
        srcAspect: Float,
        mvp: FloatArray,
        timestampNs: Long
    ) {
        if (!EGL14.eglMakeCurrent(eglDisplay, surface, surface, eglContext)) return
        GLES20.glViewport(0, 0, surfaceWidth, surfaceHeight)
        GLES20.glClearColor(0f, 0f, 0f, 1f)
        GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)

        val dstAspect = surfaceWidth.toFloat() / surfaceHeight.toFloat()
        var vx = 0
        var vy = 0
        var vw = surfaceWidth
        var vh = surfaceHeight
        if (srcAspect > dstAspect) {
            vh = (surfaceWidth / srcAspect).toInt().coerceAtLeast(2)
            vy = (surfaceHeight - vh) / 2
        } else {
            vw = (surfaceHeight * srcAspect).toInt().coerceAtLeast(2)
            vx = (surfaceWidth - vw) / 2
        }
        GLES20.glViewport(vx, vy, vw, vh)

        GLES20.glUseProgram(program)
        GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, texId)
        GLES20.glUniform1i(uTextureLoc, 0)
        GLES20.glUniformMatrix4fv(uTexMatrixLoc, 1, false, texMatrix, 0)
        GLES20.glUniformMatrix4fv(uMvpLoc, 1, false, mvp, 0)

        val qb = quadBuffer ?: return
        val tb = texBuffer ?: return
        GLES20.glEnableVertexAttribArray(aPositionLoc)
        GLES20.glVertexAttribPointer(aPositionLoc, 2, GLES20.GL_FLOAT, false, 8, qb)
        GLES20.glEnableVertexAttribArray(aTexCoordLoc)
        GLES20.glVertexAttribPointer(aTexCoordLoc, 2, GLES20.GL_FLOAT, false, 8, tb)
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
        GLES20.glDisableVertexAttribArray(aPositionLoc)
        GLES20.glDisableVertexAttribArray(aTexCoordLoc)

        if (timestampNs > 0) {
            try { EGLExt.eglPresentationTimeANDROID(eglDisplay, surface, timestampNs) } catch (_: Exception) {}
        }
        EGL14.eglSwapBuffers(eglDisplay, surface)
    }

    private fun releaseVideo() {
        generation++
        rendering = false
        videoReady = false
        try { captureSession?.close() } catch (_: Exception) {}
        captureSession = null
        try { cameraDevice?.close() } catch (_: Exception) {}
        cameraDevice = null
        try { cameraSurfaceTexture?.setOnFrameAvailableListener(null) } catch (_: Exception) {}
        try { cameraSurfaceTexture?.release() } catch (_: Exception) {}
        cameraSurfaceTexture = null
        try { cameraSurface?.release() } catch (_: Exception) {}
        cameraSurface = null
        try { encoder?.stop() } catch (_: Exception) {}
        try { encoder?.release() } catch (_: Exception) {}
        encoder = null
        try { encoderSurface?.release() } catch (_: Exception) {}
        encoderSurface = null
        if (eglDisplay != EGL14.EGL_NO_DISPLAY) {
            try { EGL14.eglMakeCurrent(eglDisplay, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT) } catch (_: Exception) {}
            try { if (previewEglSurface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(eglDisplay, previewEglSurface) } catch (_: Exception) {}
            try { if (eglSurface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(eglDisplay, eglSurface) } catch (_: Exception) {}
            try { if (eglContext != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(eglDisplay, eglContext) } catch (_: Exception) {}
            try { EGL14.eglTerminate(eglDisplay) } catch (_: Exception) {}
        }
        previewEglSurface = EGL14.EGL_NO_SURFACE
        eglDisplay = EGL14.EGL_NO_DISPLAY
        eglContext = EGL14.EGL_NO_CONTEXT
        eglSurface = EGL14.EGL_NO_SURFACE
        eglConfig = null
        program = 0
        texId = 0
        quadBuffer = null
        texBuffer = null
        configBytes = ByteArray(0)
    }

    private fun startAudio() {
        if (audioThread != null) return
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED) {
            lastError = "Permissão de microfone não concedida"
            audioReady = false
            notifyState()
            return
        }
        val thread = AudioThread()
        audioThread = thread
        try {
            thread.start()
        } catch (e: Exception) {
            audioThread = null
            lastError = "Falha ao iniciar áudio: ${e.message}"
            notifyState()
        }
    }

    private fun stopAudio() {
        val thread = audioThread
        audioThread = null
        thread?.stopCapture()
        audioReady = false
    }

    private inner class AudioThread : Thread("camcore-native-audio") {
        private val active = AtomicBoolean(true)
        @Volatile private var recorder: AudioRecord? = null

        fun stopCapture() {
            active.set(false)
            try { recorder?.stop() } catch (_: Exception) {}
        }

        override fun run() {
            val sampleRate = 48000
            val minBuf = try {
                AudioRecord.getMinBufferSize(
                    sampleRate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT
                )
            } catch (_: Exception) { 4096 }
            // Buffer curto (~40 ms ou o mínimo exigido pelo aparelho) para não
            // segurar amostras antigas antes de enviar ao cliente.
            val bufSize = maxOf(minBuf, 3840)
            var record: AudioRecord? = null
            try {
                // VOICE_RECOGNITION evita processamento pesado (AEC/AGC/NS) e
                // costuma ter latência menor; MIC fica como fallback.
                val sources = intArrayOf(
                    MediaRecorder.AudioSource.VOICE_RECOGNITION,
                    MediaRecorder.AudioSource.MIC
                )
                for (source in sources) {
                    val candidate = try {
                        AudioRecord.Builder()
                            .setAudioSource(source)
                            .setAudioFormat(
                                AudioFormat.Builder()
                                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                                    .setSampleRate(sampleRate)
                                    .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                                    .build()
                            )
                            .setBufferSizeInBytes(bufSize)
                            .build()
                    } catch (_: Exception) {
                        null
                    }
                    if (candidate != null && candidate.state == AudioRecord.STATE_INITIALIZED) {
                        record = candidate
                        break
                    }
                    try { candidate?.release() } catch (_: Exception) {}
                }
                val activeRecord = record
                if (activeRecord == null) {
                    lastError = "AudioRecord não inicializou"
                    audioReady = false
                    notifyState()
                    return
                }
                recorder = activeRecord
                activeRecord.startRecording()
                audioReady = true
                notifyState()
                // 960 amostras a 48 kHz = 20 ms: blocos curtos reduzem a
                // latência sem fragmentar demais o envio pelo WebSocket.
                val samples = ShortArray(960)
                val bytes = ByteArray(samples.size * 2)
                while (active.get() && running && config.audioEnabled) {
                    val read = activeRecord.read(samples, 0, samples.size)
                    if (read > 0) {
                        var b = 0
                        for (i in 0 until read) {
                            val s = samples[i].toInt()
                            bytes[b++] = (s and 0xff).toByte()
                            bytes[b++] = ((s shr 8) and 0xff).toByte()
                        }
                        val out = if (read == samples.size) bytes else bytes.copyOf(read * 2)
                        audioPackets++
                        lastAudioAt = android.os.SystemClock.elapsedRealtime()
                        listener.onAudio(out)
                    } else if (read < 0) {
                        break
                    }
                }
            } catch (e: Exception) {
                lastError = "Erro áudio: ${e.message}"
                notifyState()
            } finally {
                try { record?.stop() } catch (_: Exception) {}
                try { record?.release() } catch (_: Exception) {}
                recorder = null
                if (audioThread === this@AudioThread) {
                    audioReady = false
                    notifyState()
                }
            }
        }
    }

    private data class EncoderCaps(
        val highProfile: Boolean,
        val highMaxLevel: Int,
        val cbr: Boolean
    )

    private var lastEncoderError = ""

    private fun probeEncoderCaps(): EncoderCaps {
        return try {
            val codec = MediaCodec.createEncoderByType(MIME_AVC)
            val caps = codec.codecInfo.getCapabilitiesForType(MIME_AVC)
            codec.release()
            val highLevels = caps.profileLevels.filter {
                it.profile == MediaCodecInfo.CodecProfileLevel.AVCProfileHigh
            }
            val highMaxLevel = highLevels.maxOfOrNull { it.level } ?: 0
            val cbr = try {
                caps.encoderCapabilities.isBitrateModeSupported(
                    MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR
                )
            } catch (_: Exception) { false }
            EncoderCaps(highLevels.isNotEmpty(), highMaxLevel, cbr)
        } catch (_: Exception) {
            EncoderCaps(false, 0, false)
        }
    }

    private fun pickAvcLevel(size: Size, caps: EncoderCaps): Int {
        val pixels = size.width.toLong() * size.height.toLong()
        val wanted = when {
            pixels > 1920L * 1080L -> MediaCodecInfo.CodecProfileLevel.AVCLevel42
            pixels > 1280L * 720L -> MediaCodecInfo.CodecProfileLevel.AVCLevel4
            else -> MediaCodecInfo.CodecProfileLevel.AVCLevel31
        }
        // Os níveis AVC são potências de dois crescentes; se o encoder não
        // suportar o nível desejado, usa o maior suportado por ele.
        return if (caps.highMaxLevel != 0 && wanted > caps.highMaxLevel) caps.highMaxLevel else wanted
    }

    private fun configureEncoder(
        gen: Int,
        size: Size,
        fps: Int,
        bitrate: Int,
        caps: EncoderCaps,
        useHighProfile: Boolean
    ): MediaCodec? {
        val codec = try {
            MediaCodec.createEncoderByType(MIME_AVC)
        } catch (e: Exception) {
            lastEncoderError = "MediaCodec H.264 indisponível: ${e.message}"
            return null
        }
        val format = MediaFormat.createVideoFormat(MIME_AVC, size.width, size.height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            try {
                if (useHighProfile) {
                    setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.AVCProfileHigh)
                    setInteger(MediaFormat.KEY_LEVEL, pickAvcLevel(size, caps))
                } else {
                    setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.AVCProfileBaseline)
                }
            } catch (_: Exception) {}
            try {
                // CBR mantém a qualidade estável em cenas com movimento e é
                // mais previsível para baixa latência; VBR como fallback.
                setInteger(
                    MediaFormat.KEY_BITRATE_MODE,
                    if (caps.cbr) MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR
                    else MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_VBR
                )
            } catch (_: Exception) {}
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                try { setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0) } catch (_: Exception) {}
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                try { setInteger(MediaFormat.KEY_LOW_LATENCY, 1) } catch (_: Exception) {}
            }
        }

        try {
            codec.setCallback(object : MediaCodec.Callback() {
                override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {}
                override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                    if (gen != generation) {
                        try { codec.releaseOutputBuffer(index, false) } catch (_: Exception) {}
                        return
                    }
                    try {
                        val out = codec.getOutputBuffer(index)
                        if (out != null && info.size > 0) {
                            val bytes = ByteArray(info.size)
                            out.position(info.offset)
                            out.limit(info.offset + info.size)
                            out.get(bytes)
                            val isConfig = (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
                            if (isConfig) {
                                // csd também chega em onOutputFormatChanged; guarda como fallback.
                                if (configBytes.isEmpty()) configBytes = toAnnexB(bytes)
                            } else if (bytes.isNotEmpty()) {
                                val key = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
                                val annex = toAnnexB(bytes)
                                val data = if (key && configBytes.isNotEmpty() && !startsWithNal(annex, "67") &&
                                        !startsWithNal(annex, "27")) {
                                    val merged = ByteArray(configBytes.size + annex.size)
                                    System.arraycopy(configBytes, 0, merged, 0, configBytes.size)
                                    System.arraycopy(annex, 0, merged, configBytes.size, annex.size)
                                    merged
                                } else {
                                    annex
                                }
                                if (data.isNotEmpty()) {
                                    framesSent++
                                    lastFrameAt = android.os.SystemClock.elapsedRealtime()
                                    listener.onH264(data, key)
                                }
                            }
                        }
                    } catch (e: Exception) {
                        lastError = "Erro saída H.264: ${e.message}"
                    } finally {
                        try { codec.releaseOutputBuffer(index, false) } catch (_: Exception) {}
                    }
                }

                override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
                    if (gen == generation) {
                        lastError = "Erro MediaCodec: ${e.message}"
                        videoReady = false
                        notifyState()
                    }
                }

                override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
                    if (gen != generation) return
                    Log.d(TAG, "output format changed gen=$gen")
                    try {
                        val baos = ByteArrayOutputStream()
                        val csd0 = format.getByteBuffer("csd-0")
                        val csd1 = format.getByteBuffer("csd-1")
                        if (csd0 != null) baos.write(toAnnexB(bufferToBytes(csd0)))
                        if (csd1 != null) baos.write(toAnnexB(bufferToBytes(csd1)))
                        if (baos.size() > 0) configBytes = baos.toByteArray()
                    } catch (_: Exception) {}
                }
            }, captureHandler)

            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surface = codec.createInputSurface()
            codec.start()
            encoderSurface = surface
            Log.d(TAG, "encoder H.264 configurado profile=${if (useHighProfile) "high" else "baseline"} mode=${if (caps.cbr) "cbr" else "vbr"} bitrate=$bitrate size=${size.width}x${size.height}")
            return codec
        } catch (e: Exception) {
            lastEncoderError = "Falha ao configurar H.264: ${e.message}"
            try { codec.release() } catch (_: Exception) {}
            try { encoderSurface?.release() } catch (_: Exception) {}
            encoderSurface = null
            return null
        }
    }

    private fun calculateBitrate(width: Int, height: Int, fps: Int): Int {
        val pixelsPerSecond = width.toLong() * height.toLong() * fps.coerceIn(1, 60)
        // ~0,20 bit/pixel: 480p ~2,5 Mbps, 720p ~5,5 Mbps, 1080p ~12,4 Mbps, 2K/4K limitados a 16 Mbps.
        val bps = (pixelsPerSecond * 0.20).toLong()
        return bps.coerceIn(2_000_000L, 16_000_000L).toInt()
    }

    private fun bufferToBytes(buffer: ByteBuffer): ByteArray {
        val dup = buffer.duplicate()
        val bytes = ByteArray(dup.remaining())
        dup.get(bytes)
        return bytes
    }

    private fun startsWithNal(data: ByteArray, hexType: String): Boolean {
        // Procura o primeiro NAL após start code e verifica o tipo (ex.: 67 = SPS).
        var start = -1
        for (i in 0 until data.size - 3) {
            if (data[i] == 0.toByte() && data[i + 1] == 0.toByte()) {
                if (data[i + 2] == 1.toByte()) { start = i + 3; break }
                if (i + 3 < data.size && data[i + 2] == 0.toByte() && data[i + 3] == 1.toByte()) {
                    start = i + 4; break
                }
            }
        }
        if (start < 0 || start >= data.size) return false
        val type = data[start].toInt() and 0xff
        return String.format("%02X", type) == hexType
    }

    private fun startsWithStartCode(data: ByteArray): Boolean {
        if (data.size >= 4 && data[0] == 0.toByte() && data[1] == 0.toByte() &&
            data[2] == 0.toByte() && data[3] == 1.toByte()) return true
        return data.size >= 3 && data[0] == 0.toByte() && data[1] == 0.toByte() && data[2] == 1.toByte()
    }

    private fun toAnnexB(data: ByteArray): ByteArray {
        if (data.isEmpty()) return data
        if (startsWithStartCode(data)) return data
        // Formato AVCC: [len 4 bytes big-endian][NAL]...
        val out = ByteArrayOutputStream(data.size + 16)
        var pos = 0
        while (pos + 4 <= data.size) {
            val len = ((data[pos].toInt() and 0xff) shl 24) or
                ((data[pos + 1].toInt() and 0xff) shl 16) or
                ((data[pos + 2].toInt() and 0xff) shl 8) or
                (data[pos + 3].toInt() and 0xff)
            if (len <= 0 || pos + 4 + len > data.size) {
                return data
            }
            out.write(0); out.write(0); out.write(0); out.write(1)
            out.write(data, pos + 4, len)
            pos += 4 + len
        }
        return if (pos == data.size) out.toByteArray() else data
    }

    companion object {
        private const val MIME_AVC = "video/avc"
        private const val TAG = "CamcoreNative"
    }
}
