package io.github.lolig4.castunion

import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Outline
import android.graphics.Typeface
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView

/** The track a sender plays without any video; [artwork] is an encoded image. */
class NowPlaying(
    val title: String?,
    val artist: String?,
    val artwork: ByteArray?,
)

/** Fills the otherwise black screen with cover, title and artist while music plays. */
class NowPlayingView(
    context: Context,
) : LinearLayout(context) {
    private val cover = ImageView(context)
    private val title = label(TITLE_SP, Color.WHITE).apply { typeface = Typeface.DEFAULT_BOLD }
    private val artist = label(ARTIST_SP, PlayerOsdStyle.COLOR_ACCENT)
    private var shownArtwork: ByteArray? = null

    init {
        orientation = VERTICAL
        gravity = Gravity.CENTER
        visibility = View.GONE
        cover.scaleType = ImageView.ScaleType.CENTER_CROP
        cover.clipToOutline = true
        cover.outlineProvider =
            object : ViewOutlineProvider() {
                override fun getOutline(
                    view: View,
                    outline: Outline,
                ) = outline.setRoundRect(0, 0, view.width, view.height, dp(CORNER_DP).toFloat())
            }
        addView(cover, LayoutParams(dp(COVER_DP), dp(COVER_DP)).apply { bottomMargin = dp(GAP_DP) })
        for (text in listOf(title, artist)) {
            addView(text, LayoutParams(dp(TEXT_WIDTH_DP), ViewGroup.LayoutParams.WRAP_CONTENT))
        }
    }

    fun render(track: NowPlaying?) {
        visibility = if (track == null) View.GONE else View.VISIBLE
        if (track == null) return
        title.text = track.title ?: context.getString(R.string.app_name)
        artist.text = track.artist.orEmpty()
        if (track.artwork === shownArtwork) return
        shownArtwork = track.artwork
        val image = track.artwork?.let(::decode)
        cover.setImageBitmap(image)
        cover.visibility = if (image == null) View.GONE else View.VISIBLE
    }

    /** Decodes at about the size shown; covers can be several times larger. */
    private fun decode(data: ByteArray) =
        BitmapFactory.Options().run {
            inJustDecodeBounds = true
            BitmapFactory.decodeByteArray(data, 0, data.size, this)
            inSampleSize = (minOf(outWidth, outHeight) / dp(COVER_DP)).coerceAtLeast(1)
            inJustDecodeBounds = false
            BitmapFactory.decodeByteArray(data, 0, data.size, this)
        }

    private fun label(
        size: Float,
        color: Int,
    ) = TextView(context).apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        setTextColor(color)
        gravity = Gravity.CENTER
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private companion object {
        const val COVER_DP = 260
        const val CORNER_DP = 16
        const val GAP_DP = 20
        const val TEXT_WIDTH_DP = 640
        const val TITLE_SP = 24f
        const val ARTIST_SP = 18f
    }
}
