package io.github.azurecj.livedps.screen

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.Image
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.DisplayMetrics
import android.view.Display
import androidx.core.content.ContextCompat

/**
 * Captures the screen for as long as the app's Rust side wants it, and keeps
 * the panel over the game up to date. A foreground service: the system only
 * lets one of those capture, and it goes on while the game is in front.
 */
class ScreenService : Service() {
    /** What a start hands over; it stays in this process. */
    private class Request(
        val session: Long,
        val resultCode: Int,
        val data: Intent,
        val answer: (String?) -> Unit
    )

    companion object {
        private const val CHANNEL = "live"
        private const val NOTIFICATION = 1
        private const val STOP = "io.github.azurecj.livedps.screen.STOP"

        /** The shorter side of the pictures, in pixels: as big as the reader needs, no bigger. */
        private const val SHORT_SIDE = 864

        /** The least time between two pictures: 30 a second at most. */
        private const val BETWEEN_PICTURES = 30L

        /** How often the panel is looked after. */
        private const val PANEL_EVERY = 60L

        private var request: Request? = null

        /** Called on the main thread. `answer` gets null, or what went wrong. */
        fun start(activity: Activity, session: Long, resultCode: Int, data: Intent, answer: (String?) -> Unit) {
            request = Request(session, resultCode, data, answer)
            try {
                ContextCompat.startForegroundService(activity, Intent(activity, ScreenService::class.java))
            } catch (e: Exception) {
                request = null
                answer("the screen reader couldn't start: ${e.message}")
            }
        }
    }

    private val main = Handler(Looper.getMainLooper())
    private var capture: Capture? = null
    private var panel: Panel? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // The Stop button; a start on its way isn't its business.
        if (intent?.action == STOP) {
            finish(tell = true)
            return START_NOT_STICKY
        }
        val asked = request
        request = null
        if (asked == null) {
            finish(tell = true)
            return START_NOT_STICKY
        }
        // One still running belongs to a session that's over.
        end(tell = false)
        try {
            showNotification()
            begin(asked)
            asked.answer(null)
        } catch (e: Exception) {
            finish(tell = false)
            asked.answer("the screen can't be read: ${e.message}")
        }
        return START_NOT_STICKY
    }

    private fun begin(asked: Request) {
        val projections = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val projection = projections.getMediaProjection(asked.resultCode, asked.data)
            ?: throw IllegalStateException("screen sharing wasn't allowed")
        capture = Capture(asked.session, projection)
        capture?.open()
        panel = Panel(this) { ScreenBridge.nextForm(asked.session) }
        main.post(tend)
    }

    /** Keeps the panel current, and ends the service once its session is over. */
    private val tend = object : Runnable {
        override fun run() {
            val session = capture?.session ?: return
            val shows = ScreenBridge.panel(session, panel?.room() ?: 1, panel?.shape() ?: IntArray(0))
            if (shows == null) {
                finish(tell = false)
                return
            }
            panel?.show(shows)
            main.postDelayed(this, PANEL_EVERY)
        }
    }

    /** Takes everything down. `tell` lets the Rust side know it wasn't its own doing. */
    private fun end(tell: Boolean) {
        main.removeCallbacks(tend)
        panel?.remove()
        panel = null
        val ending = capture
        capture = null
        ending?.close()
        if (tell && ending != null) ScreenBridge.ended(ending.session)
    }

    private fun finish(tell: Boolean) {
        end(tell)
        @Suppress("DEPRECATION")
        stopForeground(true)
        // With a start on its way the service has to live to take it.
        if (request == null) stopSelf()
    }

    /** The app was swiped away. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        finish(tell = true)
    }

    override fun onDestroy() {
        end(tell = true)
        val unanswered = request
        request = null
        unanswered?.answer?.invoke("the screen reader was closed")
        super.onDestroy()
    }

    private fun showNotification() {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "Live mode", NotificationManager.IMPORTANCE_LOW)
            )
            Notification.Builder(this, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        val fixed = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val stop = PendingIntent.getService(this, 1, Intent(this, ScreenService::class.java).setAction(STOP), fixed)
        packageManager.getLaunchIntentForPackage(packageName)?.let {
            builder.setContentIntent(PendingIntent.getActivity(this, 0, it, fixed))
        }
        @Suppress("DEPRECATION")
        val notification = builder
            .setContentTitle("Live DPS is reading the screen")
            .setContentText("Open the game and start a stage.")
            .setSmallIcon(android.R.drawable.ic_menu_view)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(0, "Stop", stop).build())
            .build()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } else {
            startForeground(NOTIFICATION, notification)
        }
    }

    /** One capture session. Its pictures are taken and handed over on a thread of its own. */
    private inner class Capture(val session: Long, private val projection: MediaProjection) {
        private val thread = HandlerThread("live screen").apply { start() }
        private val worker = Handler(thread.looper)
        private val displays = getSystemService(Context.DISPLAY_SERVICE) as DisplayManager

        // These are only touched on `worker`, but for open() before it runs.
        @Volatile private var display: VirtualDisplay? = null
        private var reader: ImageReader? = null
        private var size = Pair(0, 0)
        private var waiting: Image? = null
        private var sentAt = 0L

        private val callback = object : MediaProjection.Callback() {
            override fun onStop() {
                // By the player from the status bar, or the screen was locked.
                main.post { if (capture === this@Capture) finish(tell = true) }
            }

            // From Android 14 on: the phone was turned.
            override fun onCapturedContentResize(width: Int, height: Int) {
                resize(width, height)
            }
        }

        /** Before Android 14 only the display itself says that it was turned. */
        private val turned = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(id: Int) {}
            override fun onDisplayRemoved(id: Int) {}
            override fun onDisplayChanged(id: Int) {
                if (id == Display.DEFAULT_DISPLAY) {
                    val now = screen()
                    resize(now.widthPixels, now.heightPixels)
                }
            }
        }

        @Suppress("DEPRECATION")
        private fun screen(): DisplayMetrics {
            val metrics = DisplayMetrics()
            displays.getDisplay(Display.DEFAULT_DISPLAY).getRealMetrics(metrics)
            return metrics
        }

        fun open() {
            projection.registerCallback(callback, worker)
            val screen = screen()
            size = pictureSize(screen.widthPixels, screen.heightPixels)
            val first = newReader()
            reader = first
            display = projection.createVirtualDisplay(
                "Live DPS", size.first, size.second, screen.densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, first.surface, null, worker
            )
            if (Build.VERSION.SDK_INT < 34) displays.registerDisplayListener(turned, worker)
        }

        private fun pictureSize(width: Int, height: Int): Pair<Int, Int> {
            val by = minOf(1.0, SHORT_SIDE.toDouble() / maxOf(1, minOf(width, height)))
            return Pair(maxOf(2, (width * by).toInt()), maxOf(2, (height * by).toInt()))
        }

        // Four: the one waiting, the newest, and room for the next to arrive.
        private fun newReader(): ImageReader =
            ImageReader.newInstance(size.first, size.second, PixelFormat.RGBA_8888, 4).apply {
                setOnImageAvailableListener({ arrived(it) }, worker)
            }

        private fun resize(width: Int, height: Int) {
            val showing = display
            if (showing == null) {
                // Told before open() was done; or closed, and then this
                // thread is about to end.
                worker.postDelayed({ resize(width, height) }, 20)
                return
            }
            val wanted = pictureSize(width, height)
            if (width <= 0 || height <= 0 || wanted == size) return
            size = wanted
            forget()
            val before = reader
            val next = newReader()
            reader = next
            showing.resize(size.first, size.second, screen().densityDpi)
            showing.surface = next.surface
            before?.close()
        }

        // Every picture is taken as it arrives, so the newest is always at
        // hand; it's handed over when it's time for the next one. A screen
        // that stops changing leaves its last picture here, not lost.
        private fun arrived(from: ImageReader) {
            if (from !== reader) return
            val newest = try {
                from.acquireLatestImage()
            } catch (e: IllegalStateException) {
                null
            } ?: return
            val scheduled = waiting != null
            waiting?.close()
            waiting = newest
            if (!scheduled) {
                worker.postDelayed(handOver, maxOf(0L, sentAt + BETWEEN_PICTURES - SystemClock.uptimeMillis()))
            }
        }

        private val handOver = Runnable {
            val image = waiting ?: return@Runnable
            waiting = null
            sentAt = SystemClock.uptimeMillis()
            try {
                val plane = image.planes[0]
                ScreenBridge.frame(session, plane.buffer, image.width, image.height, plane.rowStride)
            } finally {
                image.close()
            }
        }

        private fun forget() {
            worker.removeCallbacks(handOver)
            waiting?.close()
            waiting = null
        }

        fun close() {
            worker.post {
                if (Build.VERSION.SDK_INT < 34) displays.unregisterDisplayListener(turned)
                projection.unregisterCallback(callback)
                forget()
                display?.release()
                display = null
                reader?.close()
                reader = null
                projection.stop()
                thread.quitSafely()
            }
        }
    }
}
