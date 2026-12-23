package io.github.azurecj.livedps.screen

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.hardware.input.InputManager
import android.os.Build
import android.provider.Settings
import android.text.TextPaint
import android.text.TextUtils
import android.util.DisplayMetrics
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import org.json.JSONObject

/**
 * The panel over the game. Touches go through it.
 *
 * The capture sees the panel too, so it keeps clear of the corner buttons and
 * the deploy bar, and has none of the colours the screen reader looks for
 * (the light blue of health bars above all).
 */
class Panel(private val context: Context) {
    private val windows = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private var view: PanelView? = null
    private var shown = ""

    /** Shows what the Rust side says (`Panel` in `src-tauri/src/panel.rs`). */
    fun show(json: String) {
        if (json == shown) return
        val panel = JSONObject(json)
        if (!panel.getBoolean("visible") || !Settings.canDrawOverlays(context)) {
            remove()
            // Not remembered: the permission may be given later.
            return
        }
        val right = panel.getBoolean("right")
        val place = place(right)
        val now = view
        try {
            if (now == null) {
                val made = PanelView(context)
                made.set(panel)
                windows.addView(made, place)
                view = made
            } else {
                now.set(panel)
                val was = now.layoutParams as WindowManager.LayoutParams
                if (was.gravity != place.gravity || was.y != place.y) windows.updateViewLayout(now, place)
            }
            shown = json
        } catch (e: RuntimeException) {
            // The permission was taken back, or the screen is going away.
            remove()
        }
    }

    fun remove() {
        shown = ""
        val gone = view ?: return
        view = null
        try {
            windows.removeView(gone)
        } catch (e: IllegalArgumentException) {
            // Already gone.
        }
    }

    private fun place(right: Boolean): WindowManager.LayoutParams {
        val kind = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
        } else {
            @Suppress("DEPRECATION")
            WindowManager.LayoutParams.TYPE_PHONE
        }
        val screen = DisplayMetrics()
        @Suppress("DEPRECATION")
        windows.defaultDisplay.getRealMetrics(screen)
        return WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            kind,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
            PixelFormat.TRANSLUCENT
        ).apply {
            gravity = Gravity.TOP or (if (right) Gravity.RIGHT else Gravity.LEFT)
            x = (8 * screen.density).toInt()
            // Below the buttons in the top corners.
            y = (screen.heightPixels * 0.19).toInt()
            // From Android 12 on, touches only go through to the game under
            // a window that's see-through enough.
            alpha = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val input = context.getSystemService(Context.INPUT_SERVICE) as InputManager
                minOf(0.8f, input.maximumObscuringOpacityForTouch)
            } else {
                0.8f
            }
        }
    }
}

/** Draws the panel's lines. */
private class PanelView(context: Context) : View(context) {
    private class Row(val name: String, val dps: String, val sum: String, val skill: Boolean, val off: Boolean)

    private val dp = resources.displayMetrics.density
    private val pad = 8 * dp
    private val line = 17 * dp
    private val wide = 196 * dp

    private val words = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { textSize = 11.5f * dp }
    private val numbers = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 11.5f * dp
        typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
        textAlign = Paint.Align.RIGHT
    }
    private val back = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0xE6090C10.toInt() }

    private var state = ""
    private var team = ""
    private var note = ""
    private var rows = listOf<Row>()

    fun set(panel: JSONObject) {
        state = panel.getString("state")
        team = panel.getString("team")
        note = panel.getString("note")
        val list = panel.getJSONArray("rows")
        val before = lines()
        rows = List(list.length()) { i ->
            val row = list.getJSONObject(i)
            Row(
                row.getString("name"), row.getString("dps"), row.getString("sum"),
                row.getBoolean("skill"), row.getBoolean("off")
            )
        }
        if (lines() != before) requestLayout()
        invalidate()
    }

    private fun lines() = 1 + rows.size + (if (note.isEmpty()) 0 else 1)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(wide.toInt(), (2 * pad + lines() * line).toInt())
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawRoundRect(0f, 0f, width.toFloat(), height.toFloat(), 8 * dp, 8 * dp, back)
        val right = width - pad
        var y = pad + 12 * dp
        words.color = GREY
        canvas.drawText(state, pad, y, words)
        numbers.color = WHITE
        canvas.drawText(team, right, y, numbers)
        for (row in rows) {
            y += line
            words.color = if (row.off) DIM else WHITE
            val room = right - 98 * dp - pad
            canvas.drawText(TextUtils.ellipsize(row.name, words, room, TextUtils.TruncateAt.END).toString(), pad, y, words)
            numbers.color = if (row.skill) AMBER else if (row.off) DIM else WHITE
            canvas.drawText(row.dps, right - 48 * dp, y, numbers)
            numbers.color = GREY
            canvas.drawText(row.sum, right, y, numbers)
        }
        if (note.isNotEmpty()) {
            words.color = GREY
            canvas.drawText(note, pad, y + line, words)
        }
    }

    private companion object {
        const val WHITE = 0xFFF2F4F7.toInt()
        const val GREY = 0xFFB4B4B4.toInt()
        const val DIM = 0xFF8C8C8C.toInt()
        const val AMBER = 0xFFFFB547.toInt()
    }
}
