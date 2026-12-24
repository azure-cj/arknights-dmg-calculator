package io.github.azurecj.livedps.screen

import android.annotation.SuppressLint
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
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import org.json.JSONObject
import kotlin.math.abs

/**
 * The panel over the game. Its top bar can be dragged to move it and tapped
 * to fold it, and the boss's form can be tapped to switch it; touches
 * anywhere else on it go through to the game.
 *
 * The capture sees the panel too, so it keeps clear of the corner buttons and
 * the deploy bar, and has none of the colours the screen reader looks for
 * (the light blue of health bars above all).
 *
 * It's up to three windows: the picture of the panel, which no touch stops
 * at, and an empty one over each part that can be touched.
 */
class Panel(private val context: Context, private val switchForm: () -> Unit) {
    private val windows = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val saved = context.getSharedPreferences("panel", Context.MODE_PRIVATE)
    private var view: PanelView? = null
    private var bar: View? = null
    private var form: View? = null
    private var shown = ""

    // Where the player left it: how far in from its edge, in dp, and how far
    // down, as a part of the screen's height.
    private var right = saved.getBoolean("right", false)
    private var inset = saved.getFloat("inset", INSET)
    private var down = saved.getFloat("down", DOWN)
    private var folded = saved.getBoolean("folded", false)

    // What the panel was last asked to be, shown or not: how big, and with
    // the boss's form under it. Folded, it still needs the room for when
    // it's opened again.
    private var scale = 1f
    private var hasForm = false

    /** How many lines fit under the top bar, for the Rust side to choose from. */
    fun room(): Int {
        val screen = screen()
        val space = (BOTTOM - TOP) * screen.heightPixels
        return PanelView.linesIn(space, screen.density, scale, hasForm)
    }

    /** Shows what the Rust side says (`Panel` in `src-tauri/src/panel.rs`). */
    fun show(json: String) {
        if (json == shown) return
        val panel = JSONObject(json)
        // Before there's anything to show, it's all zeros.
        val size = panel.getDouble("scale").toFloat()
        if (size > 0f) scale = size
        hasForm = panel.getString("form").isNotEmpty()
        if (!panel.getBoolean("visible") || !Settings.canDrawOverlays(context)) {
            remove()
            // Not remembered: the permission may be given later.
            return
        }
        // Sent to the other edge from the app: it starts at its usual place there.
        if (panel.getBoolean("right") != right) {
            right = !right
            inset = INSET
            down = DOWN
            save()
        }
        try {
            val now = view ?: PanelView(context).also { it.folded = folded }
            now.set(panel)
            if (view == null) {
                windows.addView(now, place(now.wide(), now.tall(), 0, touchable = false))
                view = now
            }
            arrange()
            shown = json
        } catch (e: RuntimeException) {
            // The permission was taken back, or the screen is going away.
            remove()
        }
    }

    fun remove() {
        shown = ""
        for (gone in listOfNotNull(form, bar, view)) take(gone)
        form = null
        bar = null
        view = null
    }

    private fun take(gone: View) {
        try {
            windows.removeView(gone)
        } catch (e: IllegalArgumentException) {
            // Already gone.
        }
    }

    /** Puts every window where it belongs for what the panel shows now. */
    private fun arrange() {
        val now = view ?: return
        move(now, place(now.wide(), now.tall(), 0, touchable = false))

        val top = place(now.wide(), now.bar(), 0, touchable = true)
        val handle = bar
        if (handle == null) {
            val made = View(context)
            made.contentDescription = "Live DPS panel: drag to move, tap to fold"
            made.setOnTouchListener(Drag())
            windows.addView(made, top)
            bar = made
        } else {
            move(handle, top)
        }

        val button = form
        if (now.hasForm()) {
            val at = place(now.wide(), now.formTall(), now.formTop(), touchable = true)
            if (button == null) {
                val made = View(context)
                made.contentDescription = "Switch the boss's form"
                made.setOnClickListener {
                    it.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                    switchForm()
                }
                windows.addView(made, at)
                form = made
            } else {
                move(button, at)
            }
        } else if (button != null) {
            form = null
            take(button)
        }
    }

    private fun move(window: View, to: WindowManager.LayoutParams) {
        val was = window.layoutParams as WindowManager.LayoutParams
        val same = was.gravity == to.gravity && was.x == to.x && was.y == to.y &&
            was.width == to.width && was.height == to.height
        if (!same) windows.updateViewLayout(window, to)
    }

    @Suppress("DEPRECATION")
    private fun screen(): DisplayMetrics {
        val screen = DisplayMetrics()
        windows.defaultDisplay.getRealMetrics(screen)
        return screen
    }

    /** A window `wide` by `tall` pixels, `under` the panel's own top by that many. */
    private fun place(wide: Int, tall: Int, under: Int, touchable: Boolean): WindowManager.LayoutParams {
        val kind = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
        } else {
            @Suppress("DEPRECATION")
            WindowManager.LayoutParams.TYPE_PHONE
        }
        val flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
            WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
            (if (touchable) 0 else WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE)
        val screen = screen()
        val whole = view?.tall() ?: tall
        // It grows as operators are placed: a panel that was dragged low
        // moves up rather than onto the deploy bar.
        val lowest = maxOf(TOP * screen.heightPixels, BOTTOM * screen.heightPixels - whole)
        val from = (down * screen.heightPixels).coerceIn(TOP * screen.heightPixels, lowest)
        return WindowManager.LayoutParams(wide, tall, kind, flags, PixelFormat.TRANSLUCENT).apply {
            gravity = Gravity.TOP or (if (right) Gravity.RIGHT else Gravity.LEFT)
            x = (inset * screen.density).toInt()
            y = from.toInt() + under
            // From Android 12 on, touches only go through to the game under
            // a window that's see-through enough.
            alpha = when {
                touchable -> 1f
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
                    val input = context.getSystemService(Context.INPUT_SERVICE) as InputManager
                    minOf(0.8f, input.maximumObscuringOpacityForTouch)
                }
                else -> 0.8f
            }
        }
    }

    private fun save() {
        saved.edit()
            .putBoolean("right", right)
            .putFloat("inset", inset)
            .putFloat("down", down)
            .putBoolean("folded", folded)
            .apply()
    }

    /** The top bar: a drag moves the panel, a tap folds it or opens it again. */
    private inner class Drag : View.OnTouchListener {
        private val slop = ViewConfiguration.get(context).scaledTouchSlop
        private var fromX = 0f
        private var fromY = 0f
        private var insetThen = 0f
        private var downThen = 0f
        private var moving = false
        private var lifted = false

        // The bar isn't a button to a screen reader: there's nothing under
        // it that the app itself doesn't offer too.
        @SuppressLint("ClickableViewAccessibility")
        override fun onTouch(touched: View, event: MotionEvent): Boolean {
            val now = view ?: return false
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    val screen = screen()
                    fromX = event.rawX
                    fromY = event.rawY
                    insetThen = inset
                    // From where it is, which can be higher than it was left.
                    val at = now.layoutParams as WindowManager.LayoutParams
                    downThen = at.y / screen.heightPixels.toFloat()
                    moving = false
                    lifted = false
                }
                // With the first finger gone, the numbers are another's.
                MotionEvent.ACTION_POINTER_UP -> if (event.actionIndex == 0) lifted = true
                MotionEvent.ACTION_MOVE -> {
                    if (lifted) return true
                    val byX = event.rawX - fromX
                    val byY = event.rawY - fromY
                    if (!moving && maxOf(abs(byX), abs(byY)) < slop) return true
                    moving = true
                    val screen = screen()
                    val inward = if (right) -byX else byX
                    val most = maxOf(INSET, (screen.widthPixels - now.wide()) / screen.density - INSET)
                    inset = (insetThen + inward / screen.density).coerceIn(INSET, most)
                    down = (downThen + byY / screen.heightPixels).coerceIn(TOP, BOTTOM)
                    follow()
                }
                MotionEvent.ACTION_UP -> {
                    settle(now)
                    if (!moving && !lifted) {
                        touched.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                        folded = !folded
                        now.folded = folded
                        follow()
                    }
                    save()
                }
                MotionEvent.ACTION_CANCEL -> {
                    settle(now)
                    save()
                }
            }
            return true
        }

        /**
         * Leaves it where it is, not where the finger went: it stops above
         * the deploy bar. Else folding it would make the bar jump away.
         */
        private fun settle(now: PanelView) {
            val at = now.layoutParams as WindowManager.LayoutParams
            down = at.y / screen().heightPixels.toFloat()
        }

        private fun follow() {
            try {
                arrange()
            } catch (e: RuntimeException) {
                remove()
            }
        }
    }

    private companion object {
        /** From its edge of the screen, in dp. */
        const val INSET = 8f

        // Parts of the screen's height: where it starts, the highest it goes
        // (below the buttons in the top corners) and the lowest (above the
        // deploy bar).
        const val DOWN = 0.19f
        const val TOP = 0.17f
        const val BOTTOM = 0.8f
    }
}

/** Draws the panel: a top bar, a line for each operator, a note, the boss's form. */
private class PanelView(context: Context) : View(context) {
    private class Row(val name: String, val dps: String, val sum: String, val skill: Boolean, val off: Boolean)

    private val density = resources.displayMetrics.density
    var scale = 1f
        private set
    private var dp = density

    /** Only the top bar shows. */
    var folded = false
        set(value) {
            field = value
            invalidate()
        }

    private val words = TextPaint(Paint.ANTI_ALIAS_FLAG)
    private val numbers = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
        textAlign = Paint.Align.RIGHT
    }
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)

    private var state = ""
    private var team = ""
    private var note = ""
    private var form = ""
    private var rows = listOf<Row>()

    fun set(panel: JSONObject) {
        state = panel.getString("state")
        team = panel.getString("team")
        note = panel.getString("note")
        form = panel.getString("form")
        scale = panel.getDouble("scale").toFloat()
        dp = density * scale
        val list = panel.getJSONArray("rows")
        rows = List(list.length()) { i ->
            val row = list.getJSONObject(i)
            Row(
                row.getString("name"), row.getString("dps"), row.getString("sum"),
                row.getBoolean("skill"), row.getBoolean("off")
            )
        }
        invalidate()
    }

    fun hasForm() = form.isNotEmpty() && !folded

    fun wide() = (WIDE * dp).toInt()

    /** The top bar. */
    fun bar() = (BAR * dp).toInt()

    private fun lines() = if (folded) 0 else rows.size + (if (note.isEmpty()) 0 else 1)

    fun formTop() = ((BAR + (if (lines() == 0) 0f else 2 * GAP + lines() * LINE)) * dp).toInt()

    fun formTall() = (FORM * dp).toInt()

    fun tall() = formTop() + (if (hasForm()) formTall() else 0)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(wide(), tall())
    }

    override fun onDraw(canvas: Canvas) {
        fill.color = BACK
        canvas.drawRoundRect(0f, 0f, width.toFloat(), height.toFloat(), 9 * dp, 9 * dp, fill)
        val left = PAD * dp
        val right = width - PAD * dp

        // The dots say it can be dragged.
        fill.color = DIM
        for (i in 0..5) {
            canvas.drawCircle(left + (1.5f + 5 * (i % 2)) * dp, (BAR / 2 + 5 * (i / 2 - 1)) * dp, 1.3f * dp, fill)
        }
        words.textSize = 12 * dp
        words.color = SOFT
        canvas.drawText(state, left + 15 * dp, middle(BAR / 2 * dp, words), words)
        numbers.textSize = 14 * dp
        numbers.color = WHITE
        canvas.drawText(team, right, middle(BAR / 2 * dp, numbers), numbers)
        if (folded) return

        numbers.textSize = 12 * dp
        if (lines() > 0) line(canvas, BAR * dp)
        var y = (BAR + GAP + LINE / 2) * dp
        for (row in rows) {
            if (row.skill) {
                // A mark as well as a colour, for whoever can't tell it apart.
                fill.color = AMBER
                canvas.drawRoundRect(0f, y - 6 * dp, 3 * dp, y + 6 * dp, 1.5f * dp, 1.5f * dp, fill)
            }
            words.color = if (row.off) DIM else WHITE
            val room = right - 100 * dp - left
            val name = TextUtils.ellipsize(row.name, words, room, TextUtils.TruncateAt.END).toString()
            canvas.drawText(name, left, middle(y, words), words)
            numbers.color = if (row.skill) AMBER else DIM
            canvas.drawText(row.dps, right - 49 * dp, middle(y, numbers), numbers)
            numbers.color = if (row.off) DIM else SOFT
            canvas.drawText(row.sum, right, middle(y, numbers), numbers)
            y += LINE * dp
        }
        if (note.isNotEmpty()) {
            words.color = SOFT
            canvas.drawText(note, left, middle(y, words), words)
        }

        if (hasForm()) {
            val top = formTop().toFloat()
            line(canvas, top)
            val centre = top + FORM / 2 * dp
            words.color = WHITE
            canvas.drawText(TextUtils.ellipsize(form, words, right - left - 52 * dp, TextUtils.TruncateAt.END).toString(), left, middle(centre, words), words)
            words.color = AMBER
            words.textAlign = Paint.Align.RIGHT
            canvas.drawText("Switch", right, middle(centre, words), words)
            words.textAlign = Paint.Align.LEFT
        }
    }

    private fun line(canvas: Canvas, y: Float) {
        fill.color = LINES
        canvas.drawRect(PAD * dp, y, width - PAD * dp, y + density, fill)
    }

    /** The baseline that centres text on `y`. */
    private fun middle(y: Float, paint: Paint) = y - (paint.ascent() + paint.descent()) / 2

    companion object {
        // Sizes in dp, at medium size.
        private const val WIDE = 204f
        private const val PAD = 9f
        private const val BAR = 30f
        private const val GAP = 4f
        private const val LINE = 17f
        private const val FORM = 32f

        private const val BACK = 0xE6090C10.toInt()
        private const val LINES = 0x24FFFFFF
        private const val WHITE = 0xFFF2F4F7.toInt()
        private const val SOFT = 0xFFB4B4B4.toInt()
        private const val DIM = 0xFF8C8C8C.toInt()
        private const val AMBER = 0xFFFFB547.toInt()

        /** The lines that fit in `space` pixels, next to the top bar and maybe a form. */
        fun linesIn(space: Float, density: Float, scale: Float, form: Boolean): Int {
            val left = space / (density * scale) - BAR - 2 * GAP - (if (form) FORM else 0f)
            return (left / LINE).toInt().coerceAtLeast(1)
        }
    }
}
