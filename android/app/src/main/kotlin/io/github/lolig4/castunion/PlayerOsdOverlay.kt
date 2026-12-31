package io.github.lolig4.castunion

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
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
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.abs

/**
 * 10-foot Android TV playback OSD mounted over [androidx.media3.ui.PlayerView].
 *
 * Mirrors LeanCast's calm living-room layout — top gradient scrim with title,
 * status badges, and wall clock; transient center glass pill for buffering,
 * seek, speed, and exit confirmation; right-side volume HUD; and bottom scrim
 * with dual-layer timeline and D-pad legend — themed in CastUnion's wine dark
 * palette.
 */
class PlayerOsdOverlay(
    private val context: Context,
) {
    private val topBar: LinearLayout
    private val centerPillViews: CenterPillViews
    private val volumeHudViews: VolumeHudViews
    private val bottomBar: LinearLayout

    private lateinit var topLiveBadge: LinearLayout
    private lateinit var topTitleView: TextView
    private lateinit var topPausedBadge: LinearLayout
    private lateinit var topSpeedBadge: TextView
    private lateinit var topMuteBadge: LinearLayout
    private lateinit var topClockView: TextView

    private lateinit var vodTimelineRow: LinearLayout
    private lateinit var vodStateIcon: ImageView
    private lateinit var elapsedView: TextView
    private lateinit var durationView: TextView
    private lateinit var progressTrackContainer: FrameLayout
    private lateinit var progressBar: ProgressBar
    private lateinit var progressThumb: View

    private lateinit var liveTimelineRow: LinearLayout
    private lateinit var liveStateIcon: ImageView
    private lateinit var liveWatchedView: TextView

    private lateinit var legendVodRow: LinearLayout
    private lateinit var legendLiveRow: LinearLayout

    private val clockFormat = SimpleDateFormat("HH:mm", Locale.US)

    init {
        topBar = buildTopBar()
        centerPillViews = PlayerOsdStyle.buildCenterPill(context)
        volumeHudViews = PlayerOsdStyle.buildVolumeHud(context)
        bottomBar = buildBottomBar()
    }

    fun attachTo(root: FrameLayout) {
        root.addView(
            topBar,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.TOP,
            ),
        )
        root.addView(
            centerPillViews.root,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER,
            ),
        )
        root.addView(
            volumeHudViews.root,
            FrameLayout
                .LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    Gravity.END or Gravity.CENTER_VERTICAL,
                ).apply { rightMargin = dp(40) },
        )
        root.addView(
            bottomBar,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM,
            ),
        )
    }

    fun render(
        snapshot: PlaybackSnapshot,
        displayPositionMs: Long,
    ) {
        val paused = snapshot.state == CastPlayerState.PAUSED
        topTitleView.text = snapshot.title.ifBlank { context.getString(R.string.app_name) }
        topClockView.text = clockFormat.format(Date())
        topLiveBadge.visibility = if (snapshot.isLive) View.VISIBLE else View.GONE
        topPausedBadge.visibility = if (paused) View.VISIBLE else View.GONE
        topMuteBadge.visibility = if (snapshot.muted) View.VISIBLE else View.GONE

        if (!snapshot.isLive && abs(snapshot.playbackSpeed - 1.0f) > 0.01f) {
            topSpeedBadge.text = OsdFormatter.formatSpeed(snapshot.playbackSpeed)
            topSpeedBadge.visibility = View.VISIBLE
        } else {
            topSpeedBadge.visibility = View.GONE
        }

        val stateIconRes = if (paused) R.drawable.ic_osd_pause else R.drawable.ic_osd_play
        vodStateIcon.setImageResource(stateIconRes)
        liveStateIcon.setImageResource(stateIconRes)

        if (snapshot.isLive) {
            renderLiveTimeline(displayPositionMs)
        } else {
            renderVodTimeline(displayPositionMs, snapshot.durationMs, snapshot.bufferedPositionMs)
        }
    }

    fun showVolume(
        percent: Int,
        muted: Boolean,
    ) {
        val clamped = percent.coerceIn(0, 100)
        volumeHudViews.icon.setImageResource(if (muted) R.drawable.ic_osd_mute else R.drawable.ic_osd_volume)
        volumeHudViews.icon.setColorFilter(if (muted) PlayerOsdStyle.COLOR_DANGER else PlayerOsdStyle.COLOR_ACCENT)
        val barPx = if (muted) 0 else (dp(PlayerOsdStyle.VOLUME_BAR_HEIGHT_DP) * clamped) / 100
        volumeHudViews.fill.layoutParams =
            (volumeHudViews.fill.layoutParams as FrameLayout.LayoutParams).apply {
                height = barPx
            }
        val displayPercent = if (muted) 0 else clamped
        volumeHudViews.text.text = context.getString(R.string.osd_volume_percent, displayPercent)
        volumeHudViews.root.animate().cancel()
        volumeHudViews.root.alpha = 1f
        volumeHudViews.root.visibility = View.VISIBLE
    }

    fun showCenterMessage(
        @DrawableRes iconRes: Int,
        @ColorInt iconTint: Int,
        mainText: String,
        subText: String,
    ) {
        centerPillViews.spinner.visibility = View.GONE
        centerPillViews.icon.visibility = View.VISIBLE
        centerPillViews.icon.setImageResource(iconRes)
        centerPillViews.icon.setColorFilter(iconTint)
        centerPillViews.title.text = mainText
        centerPillViews.subtitle.text = subText
        centerPillViews.subtitle.visibility = if (subText.isBlank()) View.GONE else View.VISIBLE
        centerPillViews.root.animate().cancel()
        centerPillViews.root.alpha = 1f
        centerPillViews.root.visibility = View.VISIBLE
    }

    fun showBuffering(subText: String) {
        centerPillViews.icon.visibility = View.GONE
        centerPillViews.spinner.visibility = View.VISIBLE
        centerPillViews.title.text = context.getString(R.string.osd_loading)
        centerPillViews.subtitle.text = subText
        centerPillViews.subtitle.visibility = if (subText.isBlank()) View.GONE else View.VISIBLE
        centerPillViews.root.animate().cancel()
        centerPillViews.root.alpha = 1f
        centerPillViews.root.visibility = View.VISIBLE
    }

    fun hideCenterPillNow() {
        centerPillViews.root.animate().cancel()
        centerPillViews.root.visibility = View.GONE
    }

    fun fadeOutCenterPill() {
        centerPillViews.root
            .animate()
            .alpha(0f)
            .setDuration(200)
            .withEndAction { centerPillViews.root.visibility = View.GONE }
            .start()
    }

    fun fadeOutVolumeHud() {
        volumeHudViews.root
            .animate()
            .alpha(0f)
            .setDuration(220)
            .withEndAction { volumeHudViews.root.visibility = View.GONE }
            .start()
    }

    fun showBarsNow() {
        topBar.animate().cancel()
        bottomBar.animate().cancel()
        topBar.alpha = 1f
        bottomBar.alpha = 1f
        topBar.visibility = View.VISIBLE
        bottomBar.visibility = View.VISIBLE
    }

    fun hideBarsAnimated(shouldHide: () -> Boolean) {
        topBar
            .animate()
            .alpha(0f)
            .setDuration(220)
            .withEndAction { if (shouldHide()) topBar.visibility = View.GONE }
            .start()
        bottomBar
            .animate()
            .alpha(0f)
            .setDuration(220)
            .withEndAction { if (shouldHide()) bottomBar.visibility = View.GONE }
            .start()
    }

    fun dimForOledPause(stillDimmed: () -> Boolean) {
        topBar
            .animate()
            .alpha(PlayerOsdStyle.OLED_DIM_ALPHA)
            .setDuration(400)
            .start()
        bottomBar
            .animate()
            .alpha(0f)
            .setDuration(350)
            .withEndAction { if (stillDimmed()) bottomBar.visibility = View.GONE }
            .start()
    }

    private fun renderLiveTimeline(displayPositionMs: Long) {
        vodTimelineRow.visibility = View.GONE
        liveTimelineRow.visibility = View.VISIBLE
        legendVodRow.visibility = View.GONE
        legendLiveRow.visibility = View.VISIBLE
        liveWatchedView.text =
            context.getString(R.string.osd_watched_format, OsdFormatter.formatClock(displayPositionMs))
    }

    private fun renderVodTimeline(
        displayPositionMs: Long,
        durationMs: Long,
        bufferedPositionMs: Long,
    ) {
        vodTimelineRow.visibility = View.VISIBLE
        liveTimelineRow.visibility = View.GONE
        legendVodRow.visibility = View.VISIBLE
        legendLiveRow.visibility = View.GONE
        elapsedView.text = OsdFormatter.formatClock(displayPositionMs)
        durationView.text = OsdFormatter.formatClock(durationMs)
        val permille = OsdFormatter.progressPermille(displayPositionMs, durationMs)
        progressBar.progress = permille
        progressBar.secondaryProgress = OsdFormatter.progressPermille(bufferedPositionMs, durationMs)
        updateThumbPosition(permille)
    }

    private fun updateThumbPosition(permille: Int) {
        val trackW = progressTrackContainer.width
        val thumbW = progressThumb.width
        if (trackW > thumbW && thumbW > 0) {
            val usable = (trackW - thumbW).toFloat()
            progressThumb.translationX = usable * (permille / 1000f)
        }
    }

    private fun buildTopBar(): LinearLayout {
        val bar =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                background =
                    GradientDrawable(
                        GradientDrawable.Orientation.TOP_BOTTOM,
                        intArrayOf(PlayerOsdStyle.COLOR_SCRIM_TOP, PlayerOsdStyle.COLOR_SCRIM_MID, Color.TRANSPARENT),
                    )
                setPadding(dp(48), dp(26), dp(48), dp(38))
            }
        topLiveBadge =
            PlayerOsdStyle.buildDotBadge(
                context = context,
                labelRes = R.string.osd_live,
                colors =
                    BadgeColors(
                        fill = PlayerOsdStyle.COLOR_LIVE_BG,
                        stroke = PlayerOsdStyle.COLOR_LIVE_STROKE,
                        content = PlayerOsdStyle.COLOR_LIVE_TEXT,
                    ),
            )
        bar.addView(topLiveBadge, wrapParams().apply { rightMargin = dp(12) })

        topTitleView = buildTitleView()
        bar.addView(
            topTitleView,
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { rightMargin = dp(16) },
        )

        addTopStatusBadges(bar)
        return bar
    }

    private fun buildTitleView(): TextView =
        TextView(context).apply {
            text = context.getString(R.string.app_name)
            setTextColor(PlayerOsdStyle.COLOR_TEXT_PRIMARY)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
            typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
            setShadowLayer(4f, 0f, 1f, PlayerOsdStyle.COLOR_SHADOW)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }

    private fun addTopStatusBadges(bar: LinearLayout) {
        topPausedBadge =
            PlayerOsdStyle.buildIconBadge(
                context = context,
                iconRes = R.drawable.ic_osd_pause,
                labelRes = R.string.osd_paused,
                colors =
                    BadgeColors(
                        fill = PlayerOsdStyle.COLOR_WARN_BG,
                        stroke = PlayerOsdStyle.COLOR_WARN_STROKE,
                        content = PlayerOsdStyle.COLOR_WARN_ACCENT,
                    ),
            )
        bar.addView(topPausedBadge, wrapParams().apply { rightMargin = dp(8) })

        topSpeedBadge =
            TextView(context).apply {
                visibility = View.GONE
                setTextColor(PlayerOsdStyle.COLOR_TEXT_PRIMARY)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
                fontFeatureSettings = "tnum"
                setPadding(dp(10), dp(4), dp(10), dp(4))
                background =
                    PlayerOsdStyle.pillDrawable(
                        context,
                        PlayerOsdStyle.COLOR_ACCENT_BG,
                        PlayerOsdStyle.COLOR_ACCENT_STROKE,
                    )
            }
        bar.addView(topSpeedBadge, wrapParams().apply { rightMargin = dp(8) })

        topMuteBadge =
            PlayerOsdStyle.buildIconBadge(
                context = context,
                iconRes = R.drawable.ic_osd_mute,
                labelRes = R.string.osd_muted,
                colors =
                    BadgeColors(
                        fill = PlayerOsdStyle.COLOR_GLASS_BG,
                        stroke = PlayerOsdStyle.COLOR_GLASS_STROKE,
                        content = PlayerOsdStyle.COLOR_TEXT_SECONDARY,
                    ),
            )
        bar.addView(topMuteBadge, wrapParams().apply { rightMargin = dp(8) })

        topClockView =
            TextView(context).apply {
                text = clockFormat.format(Date())
                setTextColor(PlayerOsdStyle.COLOR_TEXT_PRIMARY)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 15.5f)
                typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
                fontFeatureSettings = "tnum"
                setShadowLayer(4f, 0f, 1f, PlayerOsdStyle.COLOR_SHADOW)
            }
        bar.addView(topClockView, wrapParams().apply { leftMargin = dp(4) })
    }

    private fun buildBottomBar(): LinearLayout {
        val bar =
            LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                background =
                    GradientDrawable(
                        GradientDrawable.Orientation.BOTTOM_TOP,
                        intArrayOf(
                            PlayerOsdStyle.COLOR_SCRIM_BOTTOM,
                            PlayerOsdStyle.COLOR_SCRIM_BOTTOM_MID,
                            Color.TRANSPARENT,
                        ),
                    )
                setPadding(dp(48), dp(46), dp(48), dp(28))
            }

        vodTimelineRow = buildVodTimelineRow()
        liveTimelineRow = buildLiveTimelineRow()
        legendVodRow =
            PlayerOsdStyle.buildKeycapLegend(
                context,
                listOf(
                    R.string.osd_key_ok to R.string.osd_legend_play_pause,
                    R.string.osd_key_seek to R.string.osd_legend_seek,
                    R.string.osd_key_speed to R.string.osd_legend_speed,
                    R.string.osd_key_back to R.string.osd_legend_exit,
                ),
            )
        legendLiveRow =
            PlayerOsdStyle
                .buildKeycapLegend(
                    context,
                    listOf(
                        R.string.osd_key_ok to R.string.osd_legend_play_pause,
                        R.string.osd_key_back to R.string.osd_legend_exit,
                    ),
                ).apply { visibility = View.GONE }

        val matchWrap =
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        bar.addView(vodTimelineRow, matchWrap)
        bar.addView(liveTimelineRow, LinearLayout.LayoutParams(matchWrap))
        bar.addView(legendVodRow, LinearLayout.LayoutParams(matchWrap).apply { topMargin = dp(14) })
        bar.addView(legendLiveRow, LinearLayout.LayoutParams(matchWrap).apply { topMargin = dp(14) })
        return bar
    }

    private fun buildVodTimelineRow(): LinearLayout {
        val row =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
        vodStateIcon =
            ImageView(context).apply {
                contentDescription = null
                setImageResource(R.drawable.ic_osd_play)
                setColorFilter(PlayerOsdStyle.COLOR_TEXT_PRIMARY)
            }
        row.addView(vodStateIcon, LinearLayout.LayoutParams(dp(20), dp(20)).apply { rightMargin = dp(12) })

        elapsedView = PlayerOsdStyle.buildTimeLabel(context, PlayerOsdStyle.COLOR_TEXT_PRIMARY, Typeface.BOLD)
        row.addView(elapsedView, wrapParams().apply { rightMargin = dp(14) })

        progressTrackContainer =
            FrameLayout(context).apply {
                clipChildren = false
                clipToPadding = false
                addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
                    updateThumbPosition(progressBar.progress)
                }
            }
        progressBar =
            ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal).apply {
                max = 1000
                progress = 0
                secondaryProgress = 0
                progressDrawable = PlayerOsdStyle.buildProgressDrawable(context)
            }
        progressTrackContainer.addView(
            progressBar,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(7), Gravity.CENTER_VERTICAL),
        )
        progressThumb =
            View(context).apply {
                background =
                    GradientDrawable().apply {
                        shape = GradientDrawable.OVAL
                        setColor(PlayerOsdStyle.COLOR_TEXT_PRIMARY)
                        setStroke(dp(2), PlayerOsdStyle.COLOR_ACCENT)
                    }
            }
        progressTrackContainer.addView(
            progressThumb,
            FrameLayout.LayoutParams(dp(14), dp(14), Gravity.CENTER_VERTICAL or Gravity.START),
        )
        row.addView(progressTrackContainer, LinearLayout.LayoutParams(0, dp(20), 1f))

        durationView = PlayerOsdStyle.buildTimeLabel(context, PlayerOsdStyle.COLOR_TEXT_SECONDARY, Typeface.NORMAL)
        row.addView(durationView, wrapParams().apply { leftMargin = dp(14) })
        return row
    }

    private fun buildLiveTimelineRow(): LinearLayout {
        val row =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                visibility = View.GONE
            }
        liveStateIcon =
            ImageView(context).apply {
                contentDescription = null
                setImageResource(R.drawable.ic_osd_play)
                setColorFilter(PlayerOsdStyle.COLOR_ACCENT)
            }
        row.addView(liveStateIcon, LinearLayout.LayoutParams(dp(20), dp(20)).apply { rightMargin = dp(10) })

        liveWatchedView =
            TextView(context).apply {
                setTextColor(PlayerOsdStyle.COLOR_TEXT_PRIMARY)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
                fontFeatureSettings = "tnum"
            }
        row.addView(liveWatchedView, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        val liveRightTag =
            LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
            }
        liveRightTag.addView(
            View(context).apply {
                background = PlayerOsdStyle.pillDrawable(context, PlayerOsdStyle.COLOR_DANGER, null)
            },
            LinearLayout.LayoutParams(dp(8), dp(8)).apply { rightMargin = dp(6) },
        )
        liveRightTag.addView(
            TextView(context).apply {
                text = context.getString(R.string.osd_live)
                setTextColor(PlayerOsdStyle.COLOR_LIVE_TEXT)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                typeface = Typeface.DEFAULT_BOLD
            },
        )
        row.addView(liveRightTag)
        return row
    }

    private fun wrapParams(): LinearLayout.LayoutParams = PlayerOsdStyle.wrapParams()

    private fun dp(value: Int): Int = PlayerOsdStyle.dp(context, value)

    companion object {
        const val COLOR_ACCENT = PlayerOsdStyle.COLOR_ACCENT
        const val COLOR_WARN_ACCENT = PlayerOsdStyle.COLOR_WARN_ACCENT
    }
}
