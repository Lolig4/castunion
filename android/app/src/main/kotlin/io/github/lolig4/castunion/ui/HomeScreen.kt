package io.github.lolig4.castunion.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Devices
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.github.lolig4.castunion.R
import io.github.lolig4.castunion.ReceiverLifecycle
import io.github.lolig4.castunion.ReceiverStatus
import io.github.lolig4.castunion.ui.theme.CastUnionTheme
import io.github.lolig4.castunion.ui.theme.CastUnionThemeTokens

private const val WIDE_LAYOUT_BREAKPOINT_DP = 720

/** Immutable snapshot rendered by [HomeScreen]. */
@Immutable
data class DashboardUiState(
    val deviceName: String,
    val castModel: String,
    val playerPort: Int,
    val status: ReceiverStatus,
    val logText: String,
)

/**
 * CastUnion receiver dashboard: LeanCast-inspired two-column TV layout (with
 * single-column fallback on narrow/portrait screens) styled in the Hearth wine
 * dark theme, showing connection details, protocol status, quick-start steps,
 * and a collapsible receiver log tail.
 */
@Composable
fun HomeScreen(
    state: DashboardUiState,
    modifier: Modifier = Modifier,
) {
    var logExpanded by rememberSaveable { mutableStateOf(false) }

    Surface(
        modifier = modifier.fillMaxSize(),
        color = MaterialTheme.colorScheme.background,
    ) {
        BoxWithConstraints(modifier = Modifier.fillMaxSize()) {
            if (maxWidth >= WIDE_LAYOUT_BREAKPOINT_DP.dp) {
                Row(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .padding(horizontal = 36.dp, vertical = 24.dp),
                    horizontalArrangement = Arrangement.spacedBy(24.dp),
                ) {
                    HeroReceiverCard(
                        state = state,
                        fillHeight = true,
                        modifier = Modifier.weight(0.56f).fillMaxHeight(),
                    )
                    StatusAndLogColumn(
                        state = state,
                        logExpanded = logExpanded,
                        onToggleLog = { logExpanded = !logExpanded },
                        scrollable = true,
                        modifier = Modifier.weight(0.44f).fillMaxHeight(),
                    )
                }
            } else {
                Column(
                    modifier =
                        Modifier
                            .fillMaxSize()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 20.dp, vertical = 20.dp),
                    verticalArrangement = Arrangement.spacedBy(20.dp),
                ) {
                    HeroReceiverCard(
                        state = state,
                        fillHeight = false,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    StatusAndLogColumn(
                        state = state,
                        logExpanded = logExpanded,
                        onToggleLog = { logExpanded = !logExpanded },
                        scrollable = false,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
    }
}

@Composable
private fun HeroReceiverCard(
    state: DashboardUiState,
    fillHeight: Boolean,
    modifier: Modifier = Modifier,
) {
    val extended = CastUnionThemeTokens.colors
    val lifecyclePill = lifecyclePillSpec(state.status)

    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(22.dp),
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, extended.divider),
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 24.dp, vertical = 22.dp),
        ) {
            HeroBrandHeader(statusPill = lifecyclePill)

            Spacer(modifier = Modifier.height(16.dp))

            Text(
                text = stringResource(R.string.hero_device_eyebrow),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = state.deviceName,
                style = MaterialTheme.typography.displaySmall,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )

            Spacer(modifier = Modifier.height(14.dp))

            EndpointConnectionBar(
                connectionHint = state.status.connectionHint,
                playerPort = state.playerPort,
            )

            Spacer(modifier = Modifier.height(14.dp))

            DynamicStatusBox(
                status = state.status,
                accentColor = lifecyclePill.color,
            )

            if (fillHeight) {
                Spacer(modifier = Modifier.weight(1f))
                Spacer(modifier = Modifier.height(12.dp))
            } else {
                Spacer(modifier = Modifier.height(20.dp))
            }

            QuickStartFooter(useColumns = fillHeight)
        }
    }
}

@Composable
private fun HeroBrandHeader(statusPill: StatusPillSpec) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Image(
            painter = painterResource(id = R.drawable.ic_logo),
            contentDescription = stringResource(R.string.app_name),
            modifier =
                Modifier
                    .size(40.dp)
                    .clip(RoundedCornerShape(10.dp)),
        )
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = stringResource(R.string.app_name),
                style = MaterialTheme.typography.headlineMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
            )
            Text(
                text = stringResource(R.string.app_tagline),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        StatusPill(
            spec = statusPill,
            showDot = true,
        )
    }
}

@Composable
private fun EndpointConnectionBar(
    connectionHint: String,
    playerPort: Int,
) {
    val extended = CastUnionThemeTokens.colors
    val endpointText =
        connectionHint.ifBlank {
            stringResource(R.string.hero_waiting_network)
        }

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
        color = extended.surfaceRecessed,
        border = BorderStroke(1.dp, extended.divider),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = endpointText,
                style =
                    MaterialTheme.typography.bodyLarge.copy(
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.Medium,
                    ),
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = stringResource(R.string.hero_endpoint_meta, playerPort),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
    }
}

@Composable
private fun DynamicStatusBox(
    status: ReceiverStatus,
    accentColor: Color,
) {
    val extended = CastUnionThemeTokens.colors
    val isError = status.lifecycle == ReceiverLifecycle.ERROR
    val isStarting = status.lifecycle == ReceiverLifecycle.STARTING
    val hasPlayers = status.lifecycle == ReceiverLifecycle.RUNNING && status.players.isNotEmpty()
    val boxBorder =
        if (isError || hasPlayers) {
            BorderStroke(1.dp, accentColor.copy(alpha = 0.5f))
        } else {
            BorderStroke(1.dp, extended.divider)
        }

    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(14.dp),
        color = extended.surfaceRecessed,
        border = boxBorder,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 13.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (isStarting) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(14.dp),
                        color = accentColor,
                        strokeWidth = 2.dp,
                    )
                }
                Text(
                    text = statusHeaderLabel(status),
                    style = MaterialTheme.typography.labelLarge,
                    color = accentColor,
                    maxLines = 1,
                )
            }

            if (hasPlayers) {
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    status.players.forEach { playerName ->
                        PlayerChip(name = playerName)
                    }
                }
            } else {
                Text(
                    text = statusBodyCopy(status),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun statusHeaderLabel(status: ReceiverStatus): String =
    when (status.lifecycle) {
        ReceiverLifecycle.ERROR -> stringResource(R.string.status_box_label_error)
        ReceiverLifecycle.STARTING -> stringResource(R.string.status_box_label_starting)
        ReceiverLifecycle.RUNNING ->
            if (status.players.isNotEmpty()) {
                stringResource(R.string.status_box_label_advertising)
            } else {
                stringResource(R.string.status_box_label_waiting)
            }
        ReceiverLifecycle.STOPPED -> stringResource(R.string.status_box_label_stopped)
    }

@Composable
private fun PlayerChip(name: String) {
    val extended = CastUnionThemeTokens.colors
    Surface(
        shape = RoundedCornerShape(10.dp),
        color = MaterialTheme.colorScheme.surfaceVariant,
        border = BorderStroke(1.dp, extended.divider),
    ) {
        Text(
            text = name,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
        )
    }
}

@Composable
private fun statusBodyCopy(status: ReceiverStatus): String =
    when (status.lifecycle) {
        ReceiverLifecycle.RUNNING -> stringResource(R.string.status_box_waiting_desc)
        ReceiverLifecycle.STARTING -> stringResource(R.string.status_box_starting_desc)
        ReceiverLifecycle.STOPPED -> stringResource(R.string.status_box_stopped_desc)
        ReceiverLifecycle.ERROR ->
            if (status.detail.isNotBlank()) {
                stringResource(R.string.status_box_error_retrying, status.detail)
            } else {
                stringResource(R.string.status_box_error_fallback)
            }
    }

@Composable
private fun QuickStartFooter(useColumns: Boolean) {
    val extended = CastUnionThemeTokens.colors
    Column(modifier = Modifier.fillMaxWidth()) {
        HorizontalDivider(thickness = 1.dp, color = extended.divider)
        Spacer(modifier = Modifier.height(12.dp))
        Text(
            text = stringResource(R.string.guide_title),
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(modifier = Modifier.height(10.dp))
        val step1 = stringResource(R.string.guide_step_1)
        val step2 = stringResource(R.string.guide_step_2)
        val step3 = stringResource(R.string.guide_step_3)
        if (useColumns) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                QuickStartStep(number = "1", text = step1, modifier = Modifier.weight(1f))
                QuickStartStep(number = "2", text = step2, modifier = Modifier.weight(1f))
                QuickStartStep(number = "3", text = step3, modifier = Modifier.weight(1f))
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                QuickStartStep(number = "1", text = step1)
                QuickStartStep(number = "2", text = step2)
                QuickStartStep(number = "3", text = step3)
            }
        }
    }
}

@Composable
private fun QuickStartStep(
    number: String,
    text: String,
    modifier: Modifier = Modifier,
) {
    val accent = MaterialTheme.colorScheme.primary
    Row(
        modifier = modifier,
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            modifier =
                Modifier
                    .padding(top = 1.dp)
                    .size(20.dp)
                    .clip(CircleShape)
                    .background(accent.copy(alpha = 0.2f)),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = number,
                style = MaterialTheme.typography.labelMedium,
                color = accent,
            )
        }
        Text(
            text = text,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun StatusAndLogColumn(
    state: DashboardUiState,
    logExpanded: Boolean,
    onToggleLog: () -> Unit,
    scrollable: Boolean,
    modifier: Modifier = Modifier,
) {
    val lifecyclePill = lifecyclePillSpec(state.status)
    val columnModifier =
        if (scrollable) {
            modifier.verticalScroll(rememberScrollState()).padding(horizontal = 4.dp, vertical = 2.dp)
        } else {
            modifier
        }

    Column(
        modifier = columnModifier,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = stringResource(R.string.section_protocols),
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 4.dp),
        )

        GoogleCastStatusCard(
            status = state.status,
            pill = lifecyclePill,
        )

        YouTubeTvCodeCard(enabled = state.status.players.isNotEmpty())

        ConnectionInfoCard(state = state)

        BackgroundServiceCard(status = state.status)

        Spacer(modifier = Modifier.height(4.dp))

        Text(
            text = stringResource(R.string.section_diagnostics),
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 4.dp),
        )

        ReceiverLogToggleCard(
            logText = state.logText,
            expanded = logExpanded,
            onToggle = onToggleLog,
        )

        AnimatedVisibility(
            visible = logExpanded,
            enter = fadeIn() + expandVertically(),
            exit = fadeOut() + shrinkVertically(),
        ) {
            ReceiverLogPanel(logText = state.logText)
        }
    }
}

@Composable
private fun GoogleCastStatusCard(
    status: ReceiverStatus,
    pill: StatusPillSpec,
) {
    val subtitle =
        when (status.lifecycle) {
            ReceiverLifecycle.RUNNING ->
                if (status.players.isEmpty()) {
                    stringResource(R.string.protocol_google_cast_ready)
                } else {
                    pluralStringResource(
                        R.plurals.protocol_google_cast_advertising,
                        status.players.size,
                        status.players.size,
                    )
                }
            ReceiverLifecycle.STARTING -> stringResource(R.string.protocol_google_cast_starting)
            ReceiverLifecycle.ERROR -> stringResource(R.string.protocol_google_cast_error)
            ReceiverLifecycle.STOPPED -> stringResource(R.string.protocol_google_cast_stopped)
        }

    StatusActionCard(
        title = stringResource(R.string.protocol_google_cast_title),
        subtitle = subtitle,
        pill = pill,
    )
}

@Composable
private fun YouTubeTvCodeCard(enabled: Boolean) {
    var open by rememberSaveable { mutableStateOf(false) }

    StatusActionCard(
        title = stringResource(R.string.tv_code_title),
        subtitle = stringResource(R.string.tv_code_card_subtitle),
        pill =
            StatusPillSpec(
                label = stringResource(R.string.tv_code_pill),
                color = MaterialTheme.colorScheme.primary,
            ),
        onClick = { open = enabled },
    )
    if (open) {
        TvCodeDialog(onDismiss = { open = false })
    }
}

@Composable
private fun ConnectionInfoCard(state: DashboardUiState) {
    val extended = CastUnionThemeTokens.colors
    val playerCount = state.status.players.size
    val subtitle =
        if (state.status.connectionHint.isNotBlank()) {
            stringResource(
                R.string.card_bridge_endpoint_format,
                state.status.connectionHint,
                state.castModel,
            )
        } else {
            stringResource(
                R.string.card_bridge_pending_format,
                state.playerPort,
                state.castModel,
            )
        }
    val pillLabel =
        if (playerCount > 0) {
            pluralStringResource(R.plurals.card_bridge_players, playerCount, playerCount)
        } else {
            stringResource(R.string.card_bridge_no_players)
        }
    val pillColor =
        if (playerCount > 0) extended.statusRunning else MaterialTheme.colorScheme.primary

    StatusActionCard(
        title = stringResource(R.string.card_bridge_title),
        subtitle = subtitle,
        pill = StatusPillSpec(label = pillLabel, color = pillColor),
    )
}

@Composable
private fun BackgroundServiceCard(status: ReceiverStatus) {
    val extended = CastUnionThemeTokens.colors
    val pill =
        when (status.lifecycle) {
            ReceiverLifecycle.RUNNING ->
                StatusPillSpec(stringResource(R.string.status_pill_online), extended.statusRunning)
            ReceiverLifecycle.STARTING ->
                StatusPillSpec(stringResource(R.string.status_pill_starting), extended.statusStarting)
            ReceiverLifecycle.ERROR ->
                StatusPillSpec(stringResource(R.string.status_pill_retrying), extended.statusStopped)
            ReceiverLifecycle.STOPPED ->
                StatusPillSpec(stringResource(R.string.status_pill_offline), extended.statusStopped)
        }

    StatusActionCard(
        title = stringResource(R.string.card_service_title),
        subtitle = stringResource(R.string.card_service_subtitle),
        pill = pill,
    )
}

@Composable
private fun ReceiverLogToggleCard(
    logText: String,
    expanded: Boolean,
    onToggle: () -> Unit,
) {
    val lineCount =
        remember(logText) {
            if (logText.isEmpty()) 0 else logText.count { it == '\n' } + 1
        }
    val subtitle =
        when {
            lineCount == 0 -> stringResource(R.string.log_card_empty_subtitle)
            expanded -> pluralStringResource(R.plurals.log_card_lines_expanded, lineCount, lineCount)
            else -> pluralStringResource(R.plurals.log_card_lines_collapsed, lineCount, lineCount)
        }
    val pillLabel =
        stringResource(if (expanded) R.string.log_pill_hide else R.string.log_pill_show)
    val pillColor =
        if (expanded) {
            MaterialTheme.colorScheme.primary
        } else {
            MaterialTheme.colorScheme.onSurfaceVariant
        }

    StatusActionCard(
        title = stringResource(R.string.log_card_title),
        subtitle = subtitle,
        pill = StatusPillSpec(label = pillLabel, color = pillColor),
        onClick = onToggle,
    )
}

@Composable
private fun lifecyclePillSpec(status: ReceiverStatus): StatusPillSpec {
    val extended = CastUnionThemeTokens.colors
    return when (status.lifecycle) {
        ReceiverLifecycle.RUNNING ->
            if (status.players.isEmpty()) {
                StatusPillSpec(
                    label = stringResource(R.string.status_pill_ready),
                    color = extended.statusRunning,
                )
            } else {
                StatusPillSpec(
                    label = stringResource(R.string.status_pill_active),
                    color = extended.statusRunning,
                )
            }
        ReceiverLifecycle.STARTING ->
            StatusPillSpec(
                label = stringResource(R.string.status_pill_starting),
                color = extended.statusStarting,
            )
        ReceiverLifecycle.ERROR ->
            StatusPillSpec(
                label = stringResource(R.string.status_pill_error),
                color = extended.statusStopped,
            )
        ReceiverLifecycle.STOPPED ->
            StatusPillSpec(
                label = stringResource(R.string.status_pill_offline),
                color = extended.statusStopped,
            )
    }
}

@Preview(device = Devices.TV_1080p, showBackground = true)
@Composable
private fun HomeScreenTvPreview() {
    CastUnionTheme {
        HomeScreen(
            state =
                DashboardUiState(
                    deviceName = "Living Room TV",
                    castModel = "CastUnion",
                    playerPort = 8010,
                    status =
                        ReceiverStatus(
                            lifecycle = ReceiverLifecycle.RUNNING,
                            players = listOf("Living Room TV [CastUnion]"),
                            connectionHint = "192.168.1.42:8010",
                        ),
                    logText = "16:40:01 starting receiver (player bridge port 8010)\n16:40:02 NSD registered",
                ),
        )
    }
}
