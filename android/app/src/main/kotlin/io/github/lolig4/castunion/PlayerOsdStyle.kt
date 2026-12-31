package io.github.lolig4.castunion

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.ClipDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import androidx.annotation.ColorInt
import androidx.annotation.DrawableRes

/** View references for the transient center feedback/buffering pill. */
internal data class CenterPillViews(
    val root: LinearLayout,
    val icon: ImageView,
    val spinner: ProgressBar,
    val title: TextView,
    val subtitle: TextView,
)

/** View references for the right-side transient volume HUD. */
internal data class VolumeHudViews(
    val root: LinearLayout,
    val icon: ImageView,
    val fill: View,
    val text: TextView,
)

/** Fill, border, and foreground colors for a pill badge. */
internal data class BadgeColors(
    @ColorInt val fill: Int,
    @ColorInt val stroke: Int,
    @ColorInt val content: Int,
)

/** Palette tokens and reusable view factories for [PlayerOsdOverlay]. */
internal object PlayerOsdStyle {
    const val VOLUME_BAR_HEIGHT_DP = 96
    const val OLED_DIM_ALPHA = 0.35f

    const val COLOR_ACCENT = 0xFFF2A4BB.toInt()
    const val COLOR_ACCENT_LIGHT = 0xFFFFBDCF.toInt()
    const val COLOR_ACCENT_BG = 0x40F2A4BB
    const val COLOR_ACCENT_STROKE = 0x80F2A4BB.toInt()
    const val COLOR_WARN_ACCENT = 0xFFF2CE8F.toInt()
    const val COLOR_WARN_BG = 0x40F2CE8F
    const val COLOR_WARN_STROKE = 0x80F2CE8F.toInt()
    const val COLOR_TEXT_PRIMARY = 0xFFFFF4EB.toInt()
    const val COLOR_TEXT_SECONDARY = 0xFFD3BDC5.toInt()
    const val COLOR_DANGER = 0xFFFFA69E.toInt()
    const val COLOR_LIVE_BG = 0x40EF4444
    const val COLOR_LIVE_STROKE = 0x80FFA69E.toInt()
    const val COLOR_LIVE_TEXT = 0xFFFEE2E2.toInt()
    const val COLOR_GLASS_BG = 0xDC120D10.toInt()
    const val COLOR_GLASS_STROKE = 0x33FFF4EB
    const val COLOR_SCRIM_TOP = 0xE0120D10.toInt()
    const val COLOR_SCRIM_MID = 0x73120D10
    const val COLOR_SCRIM_BOTTOM = 0xF2120D10.toInt()
    const val COLOR_SCRIM_BOTTOM_MID = 0xB8120D10.toInt()
    const val COLOR_TRACK_BG = 0x33FFFFFF
    const val COLOR_BUFFERED_BG = 0x59FFFFFF
    const val COLOR_KEYCAP_BG = 0x24FFFFFF
    const val COLOR_SHADOW = 0x80000000.toInt()

    fun dp(
        context: Context,
        value: Int,
    ): Int = (context.resources.displayMetrics.density * value).toInt()

    fun wrapParams(): LinearLayout.LayoutParams =
        LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        )

    fun pillDrawable(
        context: Context,
        @ColorInt fillColor: Int,
        @ColorInt strokeColor: Int?,
    ): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(context, 999).toFloat()
            setColor(fillColor)
            if (strokeColor != null) setStroke(dp(context, 1), strokeColor)
        }

    fun buildProgressDrawable(context: Context): LayerDrawable {
        val radius = dp(context, 99).toFloat()
        val track =
            GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = radius
                setColor(COLOR_TRACK_BG)
            }
        val buffered =
            GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = radius
                setColor(COLOR_BUFFERED_BG)
            }
        val fill =
            GradientDrawable(
                GradientDrawable.Orientation.LEFT_RIGHT,
                intArrayOf(COLOR_ACCENT, COLOR_ACCENT_LIGHT),
            ).apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = radius
            }
        val bufferedClip = ClipDrawable(buffered, Gravity.START, ClipDrawable.HORIZONTAL)
        val fillClip = ClipDrawable(fill, Gravity.START, ClipDrawable.HORIZONTAL)
        return LayerDrawable(arrayOf(track, bufferedClip, fillClip)).apply {
            setId(0, android.R.id.background)
            setId(1, android.R.id.secondaryProgress)
            setId(2, android.R.id.progress)
        }
    }

    fun buildDotBadge(
        context: Context,
        labelRes: Int,
        colors: BadgeColors,
    ): LinearLayout =
        LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setPadding(dp(context, 10), dp(context, 4), dp(context, 10), dp(context, 4))
            background = pillDrawable(context, colors.fill, colors.stroke)
            addView(
                View(context).apply { background = pillDrawable(context, COLOR_DANGER, null) },
                LinearLayout.LayoutParams(dp(context, 7), dp(context, 7)).apply {
                    rightMargin = dp(context, 6)
                },
            )
            addView(
                TextView(context).apply {
                    text = context.getString(labelRes)
                    setTextColor(colors.content)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
                    typeface = Typeface.DEFAULT_BOLD
                },
            )
        }

    fun buildIconBadge(
        context: Context,
        @DrawableRes iconRes: Int,
        labelRes: Int,
        colors: BadgeColors,
    ): LinearLayout =
        LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setPadding(dp(context, 10), dp(context, 4), dp(context, 10), dp(context, 4))
            background = pillDrawable(context, colors.fill, colors.stroke)
            addView(
                ImageView(context).apply {
                    contentDescription = null
                    setImageResource(iconRes)
                    setColorFilter(colors.content)
                },
                LinearLayout.LayoutParams(dp(context, 13), dp(context, 13)).apply {
                    rightMargin = dp(context, 5)
                },
            )
            addView(
                TextView(context).apply {
                    text = context.getString(labelRes)
                    setTextColor(colors.content)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                    typeface = Typeface.DEFAULT_BOLD
                },
            )
        }

    fun buildTimeLabel(
        context: Context,
        @ColorInt textColor: Int,
        style: Int,
    ): TextView =
        TextView(context).apply {
            text = OsdFormatter.formatClock(0L)
            setTextColor(textColor)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15.5f)
            typeface = Typeface.create("sans-serif-medium", style)
            fontFeatureSettings = "tnum"
        }

    fun buildKeycapLegend(
        context: Context,
        items: List<Pair<Int, Int>>,
    ): LinearLayout {
        val row =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER
            }
        items.forEachIndexed { idx, (keyRes, descRes) ->
            val group =
                LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                }
            group.addView(
                TextView(context).apply {
                    text = context.getString(keyRes)
                    setTextColor(COLOR_TEXT_PRIMARY)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
                    typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)
                    setPadding(dp(context, 7), dp(context, 2), dp(context, 7), dp(context, 2))
                    background =
                        GradientDrawable().apply {
                            shape = GradientDrawable.RECTANGLE
                            cornerRadius = dp(context, 5).toFloat()
                            setColor(COLOR_KEYCAP_BG)
                            setStroke(dp(context, 1), COLOR_TRACK_BG)
                        }
                },
                wrapParams().apply { rightMargin = dp(context, 6) },
            )
            group.addView(
                TextView(context).apply {
                    text = context.getString(descRes)
                    setTextColor(COLOR_TEXT_SECONDARY)
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
                },
            )
            row.addView(
                group,
                wrapParams().apply { if (idx < items.lastIndex) rightMargin = dp(context, 20) },
            )
        }
        return row
    }

    fun buildCenterPill(context: Context): CenterPillViews {
        val box =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                visibility = View.GONE
                setPadding(dp(context, 26), dp(context, 16), dp(context, 28), dp(context, 16))
                background = glassCardDrawable(context, 18)
            }
        val icon =
            ImageView(context).apply {
                contentDescription = null
                setColorFilter(COLOR_ACCENT)
            }
        box.addView(
            icon,
            LinearLayout.LayoutParams(dp(context, 26), dp(context, 26)).apply { rightMargin = dp(context, 14) },
        )
        val spinner =
            ProgressBar(context).apply {
                isIndeterminate = true
                indeterminateTintList = ColorStateList.valueOf(COLOR_ACCENT)
                visibility = View.GONE
            }
        box.addView(
            spinner,
            LinearLayout.LayoutParams(dp(context, 26), dp(context, 26)).apply { rightMargin = dp(context, 14) },
        )
        val textCol = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        val title = buildSingleLineLabel(context, COLOR_TEXT_PRIMARY, 21f, Typeface.BOLD)
        val subtitle = buildSingleLineLabel(context, COLOR_TEXT_SECONDARY, 13.5f, Typeface.NORMAL)
        textCol.addView(title, wrapParams())
        textCol.addView(subtitle, wrapParams().apply { topMargin = dp(context, 2) })
        box.addView(textCol)
        return CenterPillViews(root = box, icon = icon, spinner = spinner, title = title, subtitle = subtitle)
    }

    fun buildVolumeHud(context: Context): VolumeHudViews {
        val box =
            LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER_HORIZONTAL
                visibility = View.GONE
                setPadding(dp(context, 14), dp(context, 16), dp(context, 14), dp(context, 16))
                background = glassCardDrawable(context, 16)
            }
        val icon =
            ImageView(context).apply {
                contentDescription = null
                setImageResource(R.drawable.ic_osd_volume)
                setColorFilter(COLOR_ACCENT)
            }
        box.addView(
            icon,
            LinearLayout.LayoutParams(dp(context, 20), dp(context, 20)).apply { bottomMargin = dp(context, 10) },
        )
        val track = FrameLayout(context).apply { background = pillDrawable(context, COLOR_TRACK_BG, null) }
        val fill =
            View(context).apply {
                background =
                    GradientDrawable(
                        GradientDrawable.Orientation.BOTTOM_TOP,
                        intArrayOf(COLOR_ACCENT, COLOR_ACCENT_LIGHT),
                    ).apply {
                        shape = GradientDrawable.RECTANGLE
                        cornerRadius = dp(context, 999).toFloat()
                    }
            }
        track.addView(fill, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, Gravity.BOTTOM))
        val trackHeight = dp(context, VOLUME_BAR_HEIGHT_DP)
        box.addView(
            track,
            LinearLayout.LayoutParams(dp(context, 6), trackHeight).apply { bottomMargin = dp(context, 10) },
        )
        val text =
            TextView(context).apply {
                text = context.getString(R.string.osd_volume_percent, 0)
                setTextColor(COLOR_TEXT_PRIMARY)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
                fontFeatureSettings = "tnum"
                gravity = Gravity.CENTER
                isSingleLine = true
            }
        box.addView(text, LinearLayout.LayoutParams(dp(context, 44), ViewGroup.LayoutParams.WRAP_CONTENT))
        return VolumeHudViews(root = box, icon = icon, fill = fill, text = text)
    }

    private fun glassCardDrawable(
        context: Context,
        radiusDp: Int,
    ): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(context, radiusDp).toFloat()
            setColor(COLOR_GLASS_BG)
            setStroke(dp(context, 1), COLOR_GLASS_STROKE)
        }

    private fun buildSingleLineLabel(
        context: Context,
        @ColorInt textColor: Int,
        sizeSp: Float,
        style: Int,
    ): TextView =
        TextView(context).apply {
            setTextColor(textColor)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
            typeface = Typeface.create("sans-serif-medium", style)
            fontFeatureSettings = "tnum"
            isSingleLine = true
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            maxWidth = dp(context, 420)
        }
}
