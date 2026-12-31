package io.github.lolig4.castunion

import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.LifecycleStartEffect
import io.github.lolig4.castunion.ui.DashboardUiState
import io.github.lolig4.castunion.ui.HomeScreen
import io.github.lolig4.castunion.ui.theme.CastUnionTheme
import android.provider.Settings as AndroidSettings

/**
 * CastUnion receiver dashboard backed by Jetpack Compose and Material 3.
 *
 * Always-on by design: opening the activity ensures [CastReceiverService] is
 * running, then renders live state from [ReceiverState] and [ReceiverLog].
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        // Always-on: ensure the receiver service is running.
        CastReceiverService.start(this)

        val settings = Settings(this)
        val deviceName = resolveDeviceName()
        val castModel = settings.model
        val playerPort = settings.playerPort.toInt()

        setContent {
            CastUnionTheme {
                DashboardRoute(
                    deviceName = deviceName,
                    castModel = castModel,
                    playerPort = playerPort,
                )
            }
        }
    }

    private fun resolveDeviceName(): String {
        val globalName =
            AndroidSettings.Global.getString(contentResolver, AndroidSettings.Global.DEVICE_NAME)?.trim()
        return globalName
            ?.takeIf { it.isNotEmpty() }
            ?: Build.MODEL?.takeIf { it.isNotBlank() }
            ?: getString(R.string.app_name)
    }
}

@Composable
private fun DashboardRoute(
    deviceName: String,
    castModel: String,
    playerPort: Int,
) {
    var status by remember { mutableStateOf(ReceiverState.current) }
    var logText by remember { mutableStateOf(ReceiverLog.snapshot()) }

    LifecycleStartEffect(Unit) {
        ReceiverState.setListener { status = ReceiverState.current }
        ReceiverLog.setListener { logText = ReceiverLog.snapshot() }
        status = ReceiverState.current
        logText = ReceiverLog.snapshot()
        onStopOrDispose {
            ReceiverState.setListener(null)
            ReceiverLog.setListener(null)
        }
    }

    HomeScreen(
        state =
            DashboardUiState(
                deviceName = deviceName,
                castModel = castModel,
                playerPort = playerPort,
                status = status,
                logText = logText,
            ),
    )
}
