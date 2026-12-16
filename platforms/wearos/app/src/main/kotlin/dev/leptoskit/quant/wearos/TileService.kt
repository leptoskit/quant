package dev.leptoskit.quant.wearos

import androidx.wear.protolayout.DimensionBuilders
import androidx.wear.protolayout.LayoutElementBuilders
import androidx.wear.protolayout.ResourceBuilders
import androidx.wear.protolayout.TimelineBuilders
import androidx.wear.tiles.RequestBuilders
import androidx.wear.tiles.TileBuilders
import androidx.wear.tiles.TileService as AndroidXTileService
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture

/** Glanceable recording status without waking the app. */
class TileService : AndroidXTileService() {
    override fun onTileRequest(
        requestParams: RequestBuilders.TileRequest,
    ): ListenableFuture<TileBuilders.Tile> = Futures.immediateFuture(tileAt(System.currentTimeMillis()))

    internal fun tileAt(now: Long): TileBuilders.Tile {
        val status = WatchStatus.read(this, now)
        val timeline = TimelineBuilders.Timeline.Builder()
            .addTimelineEntry(entry("Open for status").build())

        if (status != null) {
            val validity = TimelineBuilders.TimeInterval.Builder()
                .setStartMillis(status.observedAt)
                .setEndMillis(status.expiresAt)
                .build()
            timeline.addTimelineEntry(entry(status.state.label).setValidity(validity).build())
        }

        return TileBuilders.Tile.Builder()
            .setResourcesVersion("1")
            .setFreshnessIntervalMillis(5 * 60 * 1000L)
            .setTileTimeline(timeline.build())
            .build()
    }

    private fun entry(label: String): TimelineBuilders.TimelineEntry.Builder {
        val column = LayoutElementBuilders.Column.Builder()
            .setWidth(DimensionBuilders.expand())
            .addContent(LayoutElementBuilders.Text.Builder().setText("whelmo").build())
            .addContent(LayoutElementBuilders.Text.Builder().setText(label).build())
            .build()

        return TimelineBuilders.TimelineEntry.Builder()
            .setLayout(LayoutElementBuilders.Layout.Builder().setRoot(column).build())
    }

    override fun onTileResourcesRequest(
        requestParams: RequestBuilders.ResourcesRequest,
    ): ListenableFuture<ResourceBuilders.Resources> =
        Futures.immediateFuture(ResourceBuilders.Resources.Builder().setVersion("1").build())
}
