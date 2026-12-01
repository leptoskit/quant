package dev.leptoskit.quant.wearos

import android.app.Application
import android.app.KeyguardManager
import androidx.wear.protolayout.LayoutElementBuilders
import androidx.wear.watchface.complications.data.ComplicationDisplayPolicies
import androidx.wear.watchface.complications.data.ComplicationType
import androidx.wear.watchface.complications.data.ShortTextComplicationData
import java.io.File
import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class WatchStatusTest {
    private val tile = Robolectric.buildService(TileService::class.java).create().get()
    private val complication = Robolectric.buildService(ComplicationDataSource::class.java).create().get()
    private val file = tile.cacheDir.resolve(WatchStatus.FILE_NAME)

    @Test
    fun bothSurfacesReadWorkerUpdatesAndClear() {
        val recording = writeStatus("recording")
        assertSurfaces(recording, "Recording", "REC")

        val paused = writeStatus("paused")
        assertSurfaces(paused, "Paused", "Paused")

        check(file.delete())
        assertSurfaces(paused, null, "Open")
    }

    @Test
    fun bothSurfacesExpireAndHideStatusOnLockedWatch() {
        val observedAt = writeStatus("recording")
        assertSurfaces(observedAt, "Recording", "REC")
        assertSurfaces(observedAt - 1, null, "Open")
        assertSurfaces(observedAt + 6 * 60 * 1000, null, "Open")

        shadowOf(tile.getSystemService(KeyguardManager::class.java)).setIsDeviceLocked(true)
        assertSurfaces(observedAt, null, "Open")

        val preview = complication.getPreviewData(ComplicationType.SHORT_TEXT) as ShortTextComplicationData
        assertEquals("Open", badge(preview, observedAt))
    }

    private fun writeStatus(state: String): Long {
        val bytes = System.getenv("QUANT_WEAR_STATUS_FIXTURES")?.let { File(it, state).readText() }
            ?: "$state 1700000000000"
        file.writeText(bytes)
        return bytes.substringAfter(' ').toLong()
    }

    private fun assertSurfaces(now: Long, label: String?, value: String) {
        val entries = tile.tileAt(now).tileTimeline!!.timelineEntries
        assertEquals(if (label == null) 1 else 2, entries.size)
        val labels = entries.map { entry ->
            val column = entry.layout!!.root as LayoutElementBuilders.Column
            (column.contents[1] as LayoutElementBuilders.Text).text!!.value
        }
        assertEquals(listOfNotNull("Open for status", label), labels)

        val data = complication.complicationAt(now)
        assertEquals(value, badge(data, now))

        if (label != null) {
            assertEquals(ComplicationDisplayPolicies.DO_NOT_SHOW_WHEN_DEVICE_LOCKED, data.displayPolicy)
            val validUntil = entries[1].validity!!.endMillis
            assertEquals(now + 6 * 60 * 1000, validUntil)
            assertEquals(Instant.ofEpochMilli(validUntil), data.validTimeRange.endDateTimeMillis)
        }
    }

    private fun badge(data: ShortTextComplicationData, now: Long): String =
        data.text.getTextAt(complication.resources, Instant.ofEpochMilli(now)).toString()
}
