package io.github.michaelmassoni.bloodline

import android.app.Application
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.edit
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.michaelmassoni.bloodline.core.BloodlineException
import io.github.michaelmassoni.bloodline.core.LayoutOptions
import io.github.michaelmassoni.bloodline.core.Session
import io.github.michaelmassoni.bloodline.core.TreeLayout
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the screen shows. Everything in it comes from the core; the app only draws it. */
data class TreeState(
    val loading: Boolean = false,
    val name: String = "",
    val readOnly: Boolean = false,
    val issues: List<String> = emptyList(),
    val focus: String? = null,
    val layout: TreeLayout? = null,
    val photos: Map<String, ImageBitmap> = emptyMap(),
    val error: String? = null,
)

/**
 * Holds the open tree (a core [Session]) across configuration changes. Files are read through
 * the Storage Access Framework, so they can live in any folder a sync app manages.
 */
class TreeViewModel(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("bloodline", 0)
    private var session: Session? = null
    private var options: LayoutOptions? = null

    private val _state = MutableStateFlow(TreeState())
    val state: StateFlow<TreeState> = _state.asStateFlow()

    /** Reopens the last file, if the app still has permission to read it. */
    fun reopenLast() {
        val uri = prefs.getString(LAST_FILE, null)?.let(Uri::parse) ?: return
        val granted = getApplication<Application>().contentResolver.persistedUriPermissions
            .any { it.uri == uri && it.isReadPermission }
        if (granted) open(uri, persist = false)
    }

    /**
     * Opens a `.bloodline` file. Files picked with the system picker are remembered and reopened
     * next time; files opened from another app (a VIEW intent) usually can't be.
     */
    fun open(uri: Uri, persist: Boolean = true) {
        _state.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val app = getApplication<Application>()
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val bytes = app.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                        ?: error("The file couldn't be read.")
                    Session.open(bytes)
                }
            }
            result.onSuccess { s ->
                if (persist) remember(uri)
                session?.close()
                session = s
                options = s.defaultOptions()
                _state.value = TreeState(
                    name = s.treeName(),
                    readOnly = s.isReadOnly(),
                    issues = s.issues(),
                )
                s.startPerson()?.let(::focus)
            }.onFailure { e ->
                _state.update { it.copy(loading = false, error = message(e)) }
            }
        }
    }

    /** Redraws the tree around [person]. */
    fun focus(person: String) {
        val s = session ?: return
        val opts = options ?: return
        viewModelScope.launch {
            val result = withContext(Dispatchers.Default) {
                runCatching {
                    val layout = s.layout(person, opts)
                    layout to loadPhotos(s, layout, _state.value.photos)
                }
            }
            result.onSuccess { (layout, photos) ->
                _state.update {
                    it.copy(loading = false, focus = person, layout = layout, photos = photos)
                }
            }.onFailure { e ->
                _state.update { it.copy(loading = false, error = message(e)) }
            }
        }
    }

    /** Back to the person the tree opens on. */
    fun goHome() {
        session?.startPerson()?.let(::focus)
    }

    fun dismissError() = _state.update { it.copy(error = null) }

    override fun onCleared() {
        session?.close()
        session = null
    }

    private fun remember(uri: Uri) {
        try {
            getApplication<Application>().contentResolver
                .takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            prefs.edit { putString(LAST_FILE, uri.toString()) }
        } catch (_: SecurityException) {
            // Not a persistable grant (opened from another app): just don't remember it.
        }
    }

    private fun message(e: Throwable): String = when (e) {
        is BloodlineException.File -> e.reason
        else -> e.message
    } ?: "Something went wrong."

    companion object {
        private const val LAST_FILE = "last-file"

        /** Decodes the profile photos a layout shows, reusing ones already decoded. */
        private fun loadPhotos(
            s: Session,
            layout: TreeLayout,
            known: Map<String, ImageBitmap>,
        ): Map<String, ImageBitmap> {
            if (!layout.showPhotos) return known
            val out = known.toMutableMap()
            for (id in layout.boxes.mapNotNull { it.photo }.distinct()) {
                if (id in out) continue
                val bytes = s.media(id) ?: continue
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.let {
                    out[id] = it.asImageBitmap()
                }
            }
            return out
        }
    }
}
