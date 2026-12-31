package io.github.lolig4.castunion.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import io.github.lolig4.castunion.R
import io.github.lolig4.castunion.TvCode
import io.github.lolig4.castunion.ui.theme.CastUnionThemeTokens
import kotlinx.coroutines.delay

private const val CODE_GROUP_SIZE = 3
private const val CODE_REFRESH_MS = 4 * 60_000L
private const val CODE_RETRY_MS = 5_000L

/**
 * Shows the YouTube TV code for as long as it is open, renewing it before it
 * expires and retrying while YouTube is unreachable. Back closes it.
 */
@Composable
fun TvCodeDialog(onDismiss: () -> Unit) {
    var code by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        while (true) {
            val next = TvCode.request()
            code = next
            failed = next == null
            delay(if (next == null) CODE_RETRY_MS else CODE_REFRESH_MS)
        }
    }

    Dialog(onDismissRequest = onDismiss) {
        Surface(
            shape = RoundedCornerShape(22.dp),
            color = MaterialTheme.colorScheme.surface,
            border = BorderStroke(1.dp, CastUnionThemeTokens.colors.divider),
        ) {
            Column(
                modifier = Modifier.widthIn(max = 560.dp).padding(horizontal = 36.dp, vertical = 28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(18.dp),
            ) {
                Text(
                    text = stringResource(R.string.tv_code_title),
                    style = MaterialTheme.typography.headlineMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                TvCodeValue(code = code, failed = failed)
                Text(
                    text = stringResource(R.string.tv_code_instructions),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

@Composable
private fun TvCodeValue(
    code: String?,
    failed: Boolean,
) {
    when {
        code != null ->
            Text(
                text = code.chunked(CODE_GROUP_SIZE).joinToString(" "),
                style =
                    MaterialTheme.typography.displaySmall.copy(
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Bold,
                    ),
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
            )
        failed ->
            Text(
                text = stringResource(R.string.tv_code_failed),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
            )
        else -> CircularProgressIndicator(modifier = Modifier.size(36.dp))
    }
}
