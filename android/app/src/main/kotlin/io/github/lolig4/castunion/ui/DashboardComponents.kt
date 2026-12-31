package io.github.lolig4.castunion.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.lolig4.castunion.R
import io.github.lolig4.castunion.ui.theme.CastUnionThemeTokens

private const val FOCUS_SCALE = 1.015f
private const val FOCUS_ANIM_MS = 140
private const val LOG_TAIL_THRESHOLD_PX = 48

/** Label and accent color for a rounded status pill. */
@Immutable
data class StatusPillSpec(
    val label: String,
    val color: Color,
)

/**
 * Rounded status badge modeled on LeanCast's READY/ONLINE pills, tinted with
 * the Hearth wine semantic palette.
 */
@Composable
fun StatusPill(
    spec: StatusPillSpec,
    modifier: Modifier = Modifier,
    showDot: Boolean = false,
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(999.dp),
        color = spec.color.copy(alpha = 0.16f),
        border = BorderStroke(1.dp, spec.color.copy(alpha = 0.55f)),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            if (showDot) {
                Box(
                    modifier =
                        Modifier
                            .size(8.dp)
                            .clip(CircleShape)
                            .background(spec.color),
                )
            }
            Text(
                text = spec.label,
                style = MaterialTheme.typography.labelLarge,
                color = spec.color,
                maxLines = 1,
            )
        }
    }
}

/**
 * TV- and touch-friendly card with a high-contrast Hearth wine focus ring
 * ([io.github.lolig4.castunion.ui.theme.WineFocusRing]) and subtle focus lift.
 */
@Composable
fun FocusableWineCard(
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    val extended = CastUnionThemeTokens.colors
    val interactionSource = remember { MutableInteractionSource() }
    val isFocused by interactionSource.collectIsFocusedAsState()
    val scale by animateFloatAsState(
        targetValue = if (isFocused) FOCUS_SCALE else 1f,
        animationSpec = tween(durationMillis = FOCUS_ANIM_MS),
        label = "cardFocusScale",
    )
    val containerColor =
        if (isFocused) {
            MaterialTheme.colorScheme.surfaceVariant
        } else {
            MaterialTheme.colorScheme.surface
        }
    val border =
        if (isFocused) {
            BorderStroke(2.5.dp, extended.focusRing)
        } else {
            BorderStroke(1.dp, extended.divider)
        }
    val shape = RoundedCornerShape(16.dp)
    val baseModifier = modifier.fillMaxWidth().defaultMinSize(minHeight = 68.dp).scale(scale)

    if (onClick != null) {
        Surface(
            onClick = onClick,
            modifier = baseModifier,
            shape = shape,
            color = containerColor,
            border = border,
            interactionSource = interactionSource,
            content = content,
        )
    } else {
        Surface(
            modifier = baseModifier.focusable(interactionSource = interactionSource),
            shape = shape,
            color = containerColor,
            border = border,
            content = content,
        )
    }
}

/**
 * LeanCast-style dashboard card displaying a title, descriptive subtitle, and
 * trailing status pill.
 */
@Composable
fun StatusActionCard(
    title: String,
    subtitle: String,
    pill: StatusPillSpec,
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
) {
    FocusableWineCard(
        modifier = modifier,
        onClick = onClick,
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            StatusPill(spec = pill)
        }
    }
}

/**
 * Recessed monospace log tail container that follows incoming entries unless
 * the reader scrolled upward to inspect earlier output.
 */
@Composable
fun ReceiverLogPanel(
    logText: String,
    modifier: Modifier = Modifier,
) {
    val extended = CastUnionThemeTokens.colors
    val scrollState = rememberScrollState()
    var hasFollowedTail by remember { mutableStateOf(false) }

    LaunchedEffect(logText, scrollState.maxValue) {
        val nearBottom = scrollState.maxValue - scrollState.value <= LOG_TAIL_THRESHOLD_PX
        if (!hasFollowedTail || nearBottom) {
            scrollState.scrollTo(scrollState.maxValue)
            if (scrollState.maxValue > 0) {
                hasFollowedTail = true
            }
        }
    }

    Surface(
        modifier = modifier.fillMaxWidth().heightIn(min = 140.dp, max = 220.dp),
        shape = RoundedCornerShape(14.dp),
        color = extended.surfaceRecessed,
        border = BorderStroke(1.dp, extended.divider),
    ) {
        Box(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .verticalScroll(scrollState)
                    .padding(14.dp),
        ) {
            Text(
                text = logText.ifEmpty { stringResource(R.string.log_empty_placeholder) },
                style = MaterialTheme.typography.bodySmall,
                color =
                    if (logText.isEmpty()) {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    } else {
                        MaterialTheme.colorScheme.onSurface
                    },
            )
        }
    }
}
