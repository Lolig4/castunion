package io.github.lolig4.castunion.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

// Hearth "wine" dark palette — default CastUnion theme for living-room TVs.
val WineBackgroundDark = Color(0xFF120D10)
val WineSurface = Color(0xFF241B21)
val WineSurfaceElevated = Color(0xFF38252F)
val WineSurfaceRecessed = Color(0xFF1C1218)
val WineDivider = Color(0xFF49313E)
val WineTextPrimary = Color(0xFFFFF4EB)
val WineTextSecondary = Color(0xFFD3BDC5)
val WineTextOnAccent = Color(0xFF211017)
val WineAccent = Color(0xFFF2A4BB)
val WineAccentPressed = Color(0xFF71334B)
val WineFocusRing = Color(0xFFFFBDCF)
val WineStatusRunning = Color(0xFFA4D8B2)
val WineStatusStopped = Color(0xFFFFA69E)
val WineStatusStarting = Color(0xFFF2CE8F)

/**
 * Semantic CastUnion tokens beyond Material 3's standard [androidx.compose.material3.ColorScheme].
 */
@Immutable
data class CastUnionExtendedColors(
    val surfaceRecessed: Color,
    val divider: Color,
    val focusRing: Color,
    val statusRunning: Color,
    val statusStopped: Color,
    val statusStarting: Color,
)

val WineExtendedColors =
    CastUnionExtendedColors(
        surfaceRecessed = WineSurfaceRecessed,
        divider = WineDivider,
        focusRing = WineFocusRing,
        statusRunning = WineStatusRunning,
        statusStopped = WineStatusStopped,
        statusStarting = WineStatusStarting,
    )
