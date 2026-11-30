package dev.leptoskit.quant.wearos

import android.app.Application
import android.content.ComponentName
import android.os.FileObserver
import android.os.Handler
import android.os.Looper
import androidx.wear.watchface.complications.datasource.ComplicationDataSourceUpdateRequester
import androidx.wear.tiles.TileService as AndroidXTileService

class WearApplication : Application() {
    private lateinit var statusObserver: FileObserver

    override fun onCreate() {
        super.onCreate()

        val handler = Handler(Looper.getMainLooper())
        var shown = WatchStatus.read(this)?.state
        statusObserver = object : FileObserver(cacheDir, FileObserver.MOVED_TO or FileObserver.DELETE) {
            override fun onEvent(event: Int, path: String?) {
                if (path != WatchStatus.FILE_NAME) return

                handler.post {
                    val current = WatchStatus.read(this@WearApplication)?.state
                    if (current == shown) return@post

                    shown = current
                    refreshSurfaces()
                }
            }
        }.also { it.startWatching() }
    }

    private fun refreshSurfaces() {
        AndroidXTileService.getUpdater(this).requestUpdate(TileService::class.java)
        ComplicationDataSourceUpdateRequester.create(
            this,
            ComponentName(this, ComplicationDataSource::class.java),
        ).requestUpdateAll()
    }
}
