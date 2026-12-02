package io.github.michaelmassoni.bloodline

import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Process
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.content.edit
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.michaelmassoni.bloodline.core.BloodlineException
import io.github.michaelmassoni.bloodline.core.ConflictInfo
import io.github.michaelmassoni.bloodline.core.History
import io.github.michaelmassoni.bloodline.core.LayoutOptions
import io.github.michaelmassoni.bloodline.core.ListedPerson
import io.github.michaelmassoni.bloodline.core.NewRelative
import io.github.michaelmassoni.bloodline.core.PersonDetails
import io.github.michaelmassoni.bloodline.core.SaveStep
import io.github.michaelmassoni.bloodline.core.Session
import io.github.michaelmassoni.bloodline.core.SyncResult
import io.github.michaelmassoni.bloodline.core.TreeLayout
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** What the screens show. Everything in it comes from the core; the app only draws it. */
data class TreeState(
    val loading: Boolean = false,
    val name: String = "",
    /** Made by a newer Bloodline: shown, never saved. */
    val readOnly: Boolean = false,
    /** Whether Android lets the app write to the file (not always so for files from other apps). */
    val canWrite: Boolean = true,
    val issues: List<String> = emptyList(),
    val focus: String? = null,
    val layout: TreeLayout? = null,
    /** The focused person, for the card under the tree. */
    val focused: PersonDetails? = null,
    val photos: Map<String, ImageBitmap> = emptyMap(),
    val history: History? = null,
    /** A short message for the snackbar. */
    val message: String? = null,
    /** Changes from another device that clash with this device's: the user picks per field. */
    val conflicts: List<ConflictInfo>? = null,
    /** Why the last save failed, until a save succeeds. */
    val saveError: String? = null,
) {
    val editable get() = layout != null && !readOnly && canWrite
}

/** Which screen is showing. The tree is always underneath. */
sealed interface Page {
    data object Tree : Page

    /** A person's details. `fresh` when just added: the first field gets the keyboard. */
    data class Person(val id: String, val fresh: Boolean = false) : Page

    /** Choosing someone: to show (search), or to make an existing partner or parent of [person]. */
    data class Pick(val kind: PickKind, val person: String? = null) : Page
}

enum class PickKind { Search, Partner, Parent }

/**
 * Holds the open tree (a core [Session]) across configuration changes. Files are read and
 * written through the Storage Access Framework, so they can live in any folder a sync app
 * manages. Changes are saved a moment after each edit and when the app goes to the background;
 * changes another device made to the file are merged in first, as on the desktop.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class TreeViewModel(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("bloodline", 0)
    private val dataDir = app.filesDir.resolve("sync").absolutePath

    /** Every call into the session runs here, one at a time and in order. */
    private val core = Dispatchers.IO.limitedParallelism(1)

    private var session: Session? = null
    private var file: Uri? = null
    private var options: LayoutOptions? = null
    private var saveJob: Job? = null

    private val _state = MutableStateFlow(TreeState())
    val state: StateFlow<TreeState> = _state.asStateFlow()

    private val _pages = MutableStateFlow<List<Page>>(listOf(Page.Tree))
    val pages: StateFlow<List<Page>> = _pages.asStateFlow()

    /** The details of the person on the person page. */
    private val _person = MutableStateFlow<PersonDetails?>(null)
    val person: StateFlow<PersonDetails?> = _person.asStateFlow()

    // ---- Files ----------------------------------------------------------------------------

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
        _state.update { it.copy(loading = true) }
        viewModelScope.launch {
            saveNow()
            val app = getApplication<Application>()
            val result = withContext(core) {
                runCatching {
                    val bytes = app.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                        ?: error("The file couldn't be read.")
                    Session.open(bytes, dataDir)
                }
            }
            result.onSuccess { s ->
                if (persist) remember(uri)
                load(s, uri)
            }.onFailure { e ->
                _state.update { it.copy(loading = false, message = message(e)) }
            }
        }
    }

    /** Starts a new tree in the (empty) file the user just created. */
    fun create(name: String, uri: Uri) {
        _state.update { it.copy(loading = true) }
        viewModelScope.launch {
            saveNow()
            val s = withContext(core) { Session.create(name, dataDir) }
            remember(uri)
            load(s, uri)
            if (!save()) return@launch
            s.startPerson()?.let { show(it, fresh = true) }
        }
    }

    private suspend fun load(s: Session, uri: Uri) {
        withContext(core) {
            session?.close()
            session = s
            file = uri
            options = s.defaultOptions()
        }
        _pages.value = listOf(Page.Tree)
        _state.value = TreeState(
            name = s.treeName(),
            readOnly = s.isReadOnly(),
            canWrite = canWrite(uri),
            issues = s.issues(),
            focus = s.startPerson(),
        )
        withContext(core) { refresh() }
    }

    private fun remember(uri: Uri) {
        val resolver = getApplication<Application>().contentResolver
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        try {
            resolver.takePersistableUriPermission(uri, both)
        } catch (_: SecurityException) {
            try {
                resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } catch (_: SecurityException) {
                return // Not a persistable grant (opened from another app): don't remember it.
            }
        }
        prefs.edit { putString(LAST_FILE, uri.toString()) }
    }

    private fun canWrite(uri: Uri): Boolean =
        getApplication<Application>().checkUriPermission(
            uri, Process.myPid(), Process.myUid(), Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
        ) == PackageManager.PERMISSION_GRANTED

    // ---- Saving and syncing ---------------------------------------------------------------

    /** Saves a moment after the last edit, so a burst of edits is one write. */
    private fun scheduleSave() {
        saveJob?.cancel()
        saveJob = viewModelScope.launch {
            delay(SAVE_DELAY_MS)
            save()
        }
    }

    /** Saves any unsaved changes now (the app is going to the background). */
    fun saveNow() {
        saveJob?.cancel()
        viewModelScope.launch { save() }
    }

    /**
     * Writes the tree to its file, following `format.md` ("Saving"): read what is there, merge
     * in another device's changes, keep the old version as a backup, write, and put the old
     * version back if the write fails.
     */
    private suspend fun save(): Boolean = withContext(core) {
        val s = session ?: return@withContext true
        val uri = file ?: return@withContext true
        if (!s.history().unsaved || !_state.value.editable) return@withContext true
        val resolver = getApplication<Application>().contentResolver
        val result = runCatching {
            val onDisk = resolver.openInputStream(uri)?.use { it.readBytes() } ?: ByteArray(0)
            when (val step = s.prepareSave(onDisk, stamp())) {
                is SaveStep.Conflicts -> {
                    _state.update { it.copy(conflicts = step.conflicts) }
                    false
                }
                is SaveStep.Write -> {
                    try {
                        write(uri, step.bytes)
                    } catch (e: Exception) {
                        if (onDisk.isNotEmpty()) runCatching { write(uri, onDisk) }
                        throw e
                    }
                    s.saved(step.bytes)
                    if (step.merged) {
                        refresh()
                        post("Merged changes from another device")
                    }
                    true
                }
            }
        }
        result.onSuccess { saved ->
            _state.update { it.copy(saveError = null, history = s.history()) }
            return@withContext saved
        }
        val reason = message(result.exceptionOrNull())
        _state.update { it.copy(saveError = reason, history = s.history()) }
        false
    }

    private fun write(uri: Uri, bytes: ByteArray) {
        val out = getApplication<Application>().contentResolver.openOutputStream(uri, "wt")
            ?: error("The file couldn't be written.")
        out.use { it.write(bytes) }
    }

    /** Merges in changes another device made while the app was away. */
    fun checkForChanges() {
        viewModelScope.launch {
            withContext(core) {
                val s = session ?: return@withContext
                val uri = file ?: return@withContext
                runCatching {
                    val onDisk = getApplication<Application>().contentResolver
                        .openInputStream(uri)?.use { it.readBytes() } ?: return@runCatching
                    when (val r = s.syncWith(onDisk)) {
                        is SyncResult.Conflicts -> _state.update { it.copy(conflicts = r.conflicts) }
                        is SyncResult.Merged -> if (r.changed) {
                            refresh()
                            post("Updated with changes from another device")
                        }
                        SyncResult.UpToDate -> {}
                    }
                }.onFailure { e -> post(message(e)) }
            }
        }
    }

    /** Keeps the chosen side of each conflict (`true`: the other device's), then saves. */
    fun resolveConflicts(takeTheirs: List<Boolean>) {
        _state.update { it.copy(conflicts = null) }
        edit { it.resolve(takeTheirs); null }
    }

    fun postponeConflicts() {
        _state.update { it.copy(conflicts = null) }
        viewModelScope.launch { withContext(core) { session?.postpone() } }
        post("Not saved: changes from another device are waiting for review")
    }

    fun retrySave() = saveNow()

    // ---- Navigation -----------------------------------------------------------------------

    /** Redraws the tree around [person]. */
    fun focus(person: String) {
        _state.update { it.copy(focus = person) }
        viewModelScope.launch { withContext(core) { refresh() } }
    }

    /** Back to the person the tree opens on. */
    fun goHome() {
        _pages.value = listOf(Page.Tree)
        session?.startPerson()?.let(::focus)
    }

    /** Opens a person's details (and centres the tree on them). */
    fun show(person: String, fresh: Boolean = false) {
        _state.update { it.copy(focus = person) }
        _pages.update { stack ->
            stack.filter { it is Page.Tree } + Page.Person(person, fresh)
        }
        viewModelScope.launch { withContext(core) { refresh() } }
    }

    fun pick(kind: PickKind, person: String? = null) {
        _pages.update { it + Page.Pick(kind, person) }
    }

    fun back() {
        _pages.update { if (it.size > 1) it.dropLast(1) else it }
        if (_pages.value.last() is Page.Tree) _person.value = null
        viewModelScope.launch { withContext(core) { refresh() } }
    }

    /** People to choose from on a [Page.Pick]. */
    suspend fun people(page: Page.Pick, query: String): List<ListedPerson> = withContext(core) {
        val s = session ?: return@withContext emptyList()
        when (page.kind) {
            PickKind.Search -> s.search(query)
            PickKind.Partner, PickKind.Parent -> {
                val all = s.candidates(page.person ?: return@withContext emptyList(), page.kind == PickKind.Parent)
                if (query.isBlank()) all else {
                    val matching = s.search(query).map { it.id }.toSet()
                    all.filter { it.id in matching }
                }
            }
        }
    }

    /** Someone was chosen on a [Page.Pick]. */
    fun picked(page: Page.Pick, chosen: String) {
        _pages.update { it.dropLast(1) }
        when (page.kind) {
            PickKind.Search -> show(chosen)
            PickKind.Partner -> page.person?.let { p -> edit { it.addExistingPartner(p, chosen); null } }
            PickKind.Parent -> page.person?.let { p -> edit { it.addExistingParent(p, chosen); null } }
        }
    }

    // ---- Editing --------------------------------------------------------------------------

    /**
     * Runs one edit in the core, then redraws and saves soon after. The edit may return a notice
     * for the user ("Saved the date as text …").
     */
    fun edit(block: (Session) -> String?) {
        viewModelScope.launch {
            withContext(core) {
                val s = session ?: return@withContext
                runCatching { block(s) }
                    .onSuccess { notice -> notice?.let(::post) }
                    .onFailure { e -> post(message(e)) }
                refresh()
            }
            scheduleSave()
        }
    }

    /** Adds a relative of [person] and opens their details to fill in. */
    fun addRelative(person: String, relative: NewRelative) {
        viewModelScope.launch {
            val added = withContext(core) {
                runCatching { session?.addRelative(person, relative) }
                    .onFailure { e -> post(message(e)) }
                    .getOrNull()
            }
            scheduleSave()
            added?.let { show(it, fresh = true) }
        }
    }

    fun deletePerson(person: String) {
        val s = session ?: return
        viewModelScope.launch {
            val alone = withContext(core) { s.search("").size <= 1 }
            if (alone) {
                post("A tree needs at least one person")
                return@launch
            }
            _pages.value = listOf(Page.Tree)
            edit { it.deletePerson(person); null }
        }
    }

    fun setPhoto(person: String, image: Uri) {
        viewModelScope.launch {
            val bytes = withContext(Dispatchers.IO) {
                runCatching {
                    getApplication<Application>().contentResolver.openInputStream(image)
                        ?.use { it.readBytes() }
                }.getOrNull()
            } ?: return@launch post("The picture couldn't be read")
            edit { it.setPhoto(person, bytes); null }
        }
    }

    fun undo() = edit { s -> s.undo()?.let { "Undid: $it" } }

    fun redo() = edit { s -> s.redo()?.let { "Redid: $it" } }

    fun messageShown() = _state.update { it.copy(message = null) }

    private fun post(text: String) = _state.update { it.copy(message = text) }

    /** Lays the tree out again and reloads what the open pages show. Runs on [core]. */
    private fun refresh() {
        val s = session ?: return
        val opts = options ?: return
        var focus = _state.value.focus
        if (focus == null || !s.hasPerson(focus)) focus = s.startPerson()
        if (focus == null) {
            _state.update { it.copy(loading = false, layout = null, focused = null) }
            return
        }
        // A person page whose person was deleted (or undone away) closes.
        _pages.update { stack -> stack.filter { it !is Page.Person || s.hasPerson(it.id) } }
        val result = runCatching {
            val layout = s.layout(focus, opts)
            val focused = s.details(focus)
            val page = _pages.value.lastOrNull { it is Page.Person } as Page.Person?
            val person = page?.let { s.details(it.id) }
            val photos = loadPhotos(s, layout, listOfNotNull(focused.photo, person?.photo), _state.value.photos)
            _person.value = person
            _state.update {
                it.copy(
                    loading = false,
                    name = s.treeName(),
                    focus = focus,
                    layout = layout,
                    focused = focused,
                    photos = photos,
                    history = s.history(),
                )
            }
        }
        result.onFailure { e -> _state.update { it.copy(loading = false, message = message(e)) } }
    }

    override fun onCleared() {
        session?.close()
        session = null
    }

    private fun message(e: Throwable?): String = when (e) {
        is BloodlineException.File -> e.reason
        is BloodlineException.Edit -> e.reason
        else -> e?.message
    } ?: "Something went wrong."

    companion object {
        private const val LAST_FILE = "last-file"
        private const val SAVE_DELAY_MS = 1500L

        private fun stamp(): String = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.ROOT).format(Date())

        /** Decodes the photos a layout and the open pages show, reusing ones already decoded. */
        private fun loadPhotos(
            s: Session,
            layout: TreeLayout,
            extra: List<String>,
            known: Map<String, ImageBitmap>,
        ): Map<String, ImageBitmap> {
            val wanted = (if (layout.showPhotos) layout.boxes.mapNotNull { it.photo } else emptyList()) + extra
            val out = known.filterKeys { it in wanted }.toMutableMap()
            for (id in wanted.distinct()) {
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
