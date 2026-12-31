package io.github.lolig4.castunion.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf

private val WineDarkColorScheme =
    darkColorScheme(
        primary = WineAccent,
        onPrimary = WineTextOnAccent,
        primaryContainer = WineAccentPressed,
        onPrimaryContainer = WineTextPrimary,
        secondary = WineAccent,
        onSecondary = WineTextOnAccent,
        secondaryContainer = WineSurfaceElevated,
        onSecondaryContainer = WineTextPrimary,
        background = WineBackgroundDark,
        onBackground = WineTextPrimary,
        surface = WineSurface,
        onSurface = WineTextPrimary,
        surfaceVariant = WineSurfaceElevated,
        onSurfaceVariant = WineTextSecondary,
        surfaceContainerLowest = WineSurfaceRecessed,
        surfaceContainerLow = WineBackgroundDark,
        surfaceContainer = WineSurface,
        surfaceContainerHigh = WineSurfaceElevated,
        surfaceContainerHighest = WineDivider,
        outline = WineDivider,
        outlineVariant = WineFocusRing,
        error = WineStatusStopped,
        onError = WineTextOnAccent,
    )

private val LocalCastUnionColors = staticCompositionLocalOf { WineExtendedColors }

/** Accessor for CastUnion's extended wine palette tokens inside Compose. */
object CastUnionThemeTokens {
    val colors: CastUnionExtendedColors
        @Composable
        @ReadOnlyComposable
        get() = LocalCastUnionColors.current
}

/**
 * Material 3 dark theme for CastUnion, defaulting to the Hearth wine palette.
 */
@Composable
fun CastUnionTheme(content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalCastUnionColors provides WineExtendedColors) {
        MaterialTheme(
            colorScheme = WineDarkColorScheme,
            typography = CastUnionTypography,
            content = content,
        )
    }
}
