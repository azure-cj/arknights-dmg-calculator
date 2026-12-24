package io.github.azurecj.livedps.screen

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin

@InvokeArg
class StartArgs {
    var session: Long = 0
    var panel: Boolean = true
}

/** Asks for the permissions, one after the other, then starts [ScreenService]. */
@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")
    ]
)
class ScreenPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun start(invoke: Invoke) {
        val args = invoke.parseArgs(StartArgs::class.java)
        if (args.panel && !Settings.canDrawOverlays(activity)) {
            val settings = Intent(
                Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                Uri.parse("package:" + activity.packageName)
            )
            try {
                startActivityForResult(invoke, settings, "overlayAnswered")
            } catch (e: Exception) {
                invoke.reject("this phone doesn't offer the \"Display over other apps\" setting: turn off \"Panel over the game\" and start again")
            }
            return
        }
        askForNotifications(invoke)
    }

    @ActivityCallback
    fun overlayAnswered(invoke: Invoke, result: ActivityResult) {
        // This settings page never says what was chosen.
        if (Settings.canDrawOverlays(activity)) {
            askForNotifications(invoke)
        } else {
            invoke.reject("the panel needs \"Display over other apps\". Allow it, or turn off \"Panel over the game\", and start again")
        }
    }

    /** For the notification with the Stop button. Live mode works without it. */
    private fun askForNotifications(invoke: Invoke) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissionForAlias("notifications", invoke, "notificationsAnswered")
        } else {
            askForScreen(invoke)
        }
    }

    @PermissionCallback
    fun notificationsAnswered(invoke: Invoke) {
        askForScreen(invoke)
    }

    private fun askForScreen(invoke: Invoke) {
        val projections = activity.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        try {
            // The whole screen, not a single app: then the pictures always
            // are what's on the screen, and turn with it.
            val ask = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                projections.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
            } else {
                projections.createScreenCaptureIntent()
            }
            startActivityForResult(invoke, ask, "screenAnswered")
        } catch (e: Exception) {
            invoke.reject("this phone can't share its screen: ${e.message}")
        }
    }

    @ActivityCallback
    fun screenAnswered(invoke: Invoke, result: ActivityResult) {
        val data = result.data
        if (result.resultCode != Activity.RESULT_OK || data == null) {
            invoke.reject("screen sharing wasn't allowed")
            return
        }
        val session = invoke.parseArgs(StartArgs::class.java).session
        ScreenService.start(activity, session, result.resultCode, data) { problem ->
            if (problem == null) invoke.resolve() else invoke.reject(problem)
        }
    }
}
