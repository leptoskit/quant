package dev.leptoskit.quant.wearos

import android.os.Build
import androidx.wear.watchface.complications.data.ComplicationData
import androidx.wear.watchface.complications.data.ComplicationDisplayPolicies
import androidx.wear.watchface.complications.data.ComplicationType
import androidx.wear.watchface.complications.data.PlainComplicationText
import androidx.wear.watchface.complications.data.ShortTextComplicationData
import androidx.wear.watchface.complications.data.TimeRange
import androidx.wear.watchface.complications.datasource.ComplicationRequest
import androidx.wear.watchface.complications.datasource.SuspendingComplicationDataSourceService
import java.time.Instant

/** Watch-face complication reporting recording status. */
class ComplicationDataSource : SuspendingComplicationDataSourceService() {
    override fun getPreviewData(type: ComplicationType): ComplicationData? =
        if (type == ComplicationType.SHORT_TEXT) buildShortText(null) else null

    override suspend fun onComplicationRequest(request: ComplicationRequest): ComplicationData? {
        if (request.complicationType != ComplicationType.SHORT_TEXT) {
            return null
        }
        return complicationAt(System.currentTimeMillis())
    }

    internal fun complicationAt(now: Long): ShortTextComplicationData =
        buildShortText(WatchStatus.read(this, now))

    private fun buildShortText(status: WatchStatus?): ShortTextComplicationData {
        val value = status?.state?.badge ?: "Open"
        val description = status?.state?.label ?: "Open for status"
        val data = ShortTextComplicationData.Builder(
            text = PlainComplicationText.Builder(value).build(),
            contentDescription = PlainComplicationText.Builder("whelmo. $description").build(),
        )
            .setTitle(PlainComplicationText.Builder("whelmo").build())

        if (status != null) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                data.setDisplayPolicy(ComplicationDisplayPolicies.DO_NOT_SHOW_WHEN_DEVICE_LOCKED)
            }
            data.setValidTimeRange(
                TimeRange.between(
                    Instant.ofEpochMilli(status.observedAt),
                    Instant.ofEpochMilli(status.expiresAt),
                ),
            )
        }

        return data.build()
    }
}
