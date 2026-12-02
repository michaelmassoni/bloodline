package io.github.michaelmassoni.bloodline

import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.michaelmassoni.bloodline.core.ConflictInfo
import io.github.michaelmassoni.bloodline.core.PersonDetails
import io.github.michaelmassoni.bloodline.core.choices

class MainActivity : ComponentActivity() {
    private val model: TreeViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) {
            val uri = intent?.takeIf { it.action == Intent.ACTION_VIEW }?.data
            if (uri != null) model.open(uri) else model.reopenLast()
        }
        setContent { BloodlineTheme { BloodlineScreen(model) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.action == Intent.ACTION_VIEW) intent.data?.let { model.open(it) }
    }

    /** Back in the foreground: bring in anything another device changed meanwhile. */
    override fun onStart() {
        super.onStart()
        model.checkForChanges()
    }

    /** Leaving: write unsaved changes now rather than a moment later. */
    override fun onStop() {
        super.onStop()
        model.saveNow()
    }
}

@Composable
fun BloodlineTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    val colours = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    MaterialTheme(colorScheme = colours, content = content)
}

@Composable
fun BloodlineScreen(model: TreeViewModel) {
    val state by model.state.collectAsStateWithLifecycle()
    val pages by model.pages.collectAsStateWithLifecycle()
    val person by model.person.collectAsStateWithLifecycle()
    val choices = remember { choices() }
    val snackbar = remember { SnackbarHostState() }

    LaunchedEffect(state.message) {
        state.message?.let {
            model.messageShown()
            snackbar.showSnackbar(it)
        }
    }
    BackHandler(enabled = pages.size > 1) { model.back() }

    when (val page = pages.last()) {
        is Page.Person -> {
            val d = person
            if (d != null && d.id == page.id) {
                PersonScreen(model, d, page.fresh, state, choices, snackbar)
            } else {
                TreeScreen(model, state, snackbar)
            }
        }
        is Page.Pick -> PickerScreen(model, page)
        Page.Tree -> TreeScreen(model, state, snackbar)
    }

    state.conflicts?.let { ConflictDialog(it, model) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TreeScreen(model: TreeViewModel, state: TreeState, snackbar: SnackbarHostState) {
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { model.open(it) }
    }
    // Sync apps don't always know the Bloodline MIME type, so accept any file; the core checks.
    val openFile = { picker.launch(arrayOf("application/vnd.bloodline+zip", "application/zip", "*/*")) }
    var newName by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingName by rememberSaveable { mutableStateOf("") }
    val creator = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/vnd.bloodline+zip"),
    ) { uri -> uri?.let { model.create(pendingName, it) } }
    var menu by remember { mutableStateOf(false) }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(state.name.ifEmpty { "Bloodline" }, maxLines = 1, overflow = TextOverflow.Ellipsis)
                },
                actions = {
                    if (state.layout != null) {
                        IconButton(onClick = { model.pick(PickKind.Search) }) {
                            Icon(Icons.Filled.Search, contentDescription = "Find someone")
                        }
                        UndoRedo(model, state)
                        IconButton(onClick = model::goHome) {
                            Icon(Icons.Filled.Home, contentDescription = "Back to start")
                        }
                    }
                    IconButton(onClick = { menu = true }) {
                        Icon(Icons.Filled.MoreVert, contentDescription = "More")
                    }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text("Open…") }, onClick = { menu = false; openFile() })
                        DropdownMenuItem(text = { Text("New family tree…") }, onClick = { menu = false; newName = "" })
                    }
                },
            )
        },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            val layout = state.layout
            val focus = state.focus
            when {
                layout != null && focus != null -> {
                    TreeCanvas(
                        layout = layout,
                        focus = focus,
                        photos = state.photos,
                        // Tap someone to centre the tree on them; tap them again for details.
                        onSelect = { p -> if (p == focus) model.show(p) else model.focus(p) },
                        modifier = Modifier.fillMaxSize(),
                    )
                    Notices(state, model, Modifier.align(Alignment.TopCenter))
                    state.focused?.let {
                        FocusCard(it, state, model, Modifier.align(Alignment.BottomCenter))
                    }
                }
                state.loading -> CircularProgressIndicator(Modifier.align(Alignment.Center))
                else -> Welcome(openFile, { newName = "" }, Modifier.align(Alignment.Center))
            }
        }
    }

    newName?.let { name ->
        NewTreeDialog(
            name = name,
            onName = { newName = it },
            onDismiss = { newName = null },
            onCreate = {
                pendingName = name.trim().ifEmpty { "Family" }
                newName = null
                creator.launch("$pendingName.bloodline")
            },
        )
    }
}

/** The focused person under the tree: who they are, their details, and adding relatives. */
@Composable
private fun FocusCard(d: PersonDetails, state: TreeState, model: TreeViewModel, modifier: Modifier) {
    var adding by remember { mutableStateOf(false) }
    ElevatedCard(
        modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .padding(12.dp)
            .clickable { model.show(d.id) },
    ) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(d.initials, state.photos[d.photo], 48.dp)
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(d.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (d.subtitle.isNotEmpty()) {
                    Text(
                        d.subtitle,
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            if (state.editable) {
                Box {
                    FilledTonalButton(onClick = { adding = true }) {
                        Icon(Icons.Filled.Add, contentDescription = null)
                        Text("Add", Modifier.padding(start = 4.dp))
                    }
                    DropdownMenu(expanded = adding, onDismissRequest = { adding = false }) {
                        for ((relative, label) in RelativeLabels) {
                            DropdownMenuItem(
                                text = { Text(label) },
                                enabled = relative in d.canAdd,
                                onClick = {
                                    adding = false
                                    model.addRelative(d.id, relative)
                                },
                            )
                        }
                        DropdownMenuItem(
                            text = { Text("Existing partner…") },
                            onClick = { adding = false; model.pick(PickKind.Partner, d.id) },
                        )
                        DropdownMenuItem(
                            text = { Text("Existing parent…") },
                            enabled = d.canAddExistingParent,
                            onClick = { adding = false; model.pick(PickKind.Parent, d.id) },
                        )
                    }
                }
            }
        }
    }
}

/** Why the tree can't be changed or saved, and problems found in the file. */
@Composable
private fun Notices(state: TreeState, model: TreeViewModel, modifier: Modifier) {
    val lines = buildList {
        if (state.readOnly) add("Made by a newer Bloodline: view only.")
        else if (!state.canWrite) {
            add("Opened from another app, so Bloodline can't save to it. To make changes, open it with Open.")
        }
        if (state.issues.isNotEmpty()) {
            val n = state.issues.size
            add("This file has $n problem${if (n == 1) "" else "s"} to fix on the desktop.")
        }
    }
    val error = state.saveError
    if (lines.isEmpty() && error == null) return
    Surface(
        modifier.fillMaxWidth().padding(8.dp),
        color = if (error != null) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.secondaryContainer,
        shape = MaterialTheme.shapes.medium,
    ) {
        Column(Modifier.padding(12.dp)) {
            lines.forEach { Text(it) }
            if (error != null) {
                Text("Couldn't save: $error")
                TextButton(onClick = model::retrySave) { Text("Try again") }
            }
        }
    }
}

/** Changes from another device that clash with this one's: pick a side for each. */
@Composable
private fun ConflictDialog(conflicts: List<ConflictInfo>, model: TreeViewModel) {
    val theirs = remember(conflicts) { mutableStateListOf(*conflicts.map { it.theirsChosen }.toTypedArray()) }
    AlertDialog(
        onDismissRequest = {},
        title = { Text("Changed on another device too") },
        text = {
            LazyColumn(Modifier.heightIn(max = 420.dp)) {
                item {
                    Text(
                        "These were changed differently here and on another device. Choose which to keep.",
                        modifier = Modifier.padding(bottom = 8.dp),
                    )
                }
                itemsIndexed(conflicts) { i, c ->
                    Column(Modifier.padding(vertical = 8.dp)) {
                        Text("${c.who} · ${c.what}", style = MaterialTheme.typography.titleSmall)
                        for ((value, label, other) in listOf(
                            Triple(false, "This device", c.ours),
                            Triple(true, "Other device", c.theirs),
                        )) {
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .selectable(selected = theirs[i] == value, role = Role.RadioButton) { theirs[i] = value },
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                RadioButton(selected = theirs[i] == value, onClick = null)
                                Text("$label: ${other.ifEmpty { "(empty)" }}", Modifier.padding(start = 8.dp))
                            }
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { model.resolveConflicts(theirs.toList()) }) { Text("Keep these") } },
        dismissButton = { TextButton(onClick = model::postponeConflicts) { Text("Later") } },
    )
}

@Composable
private fun NewTreeDialog(name: String, onName: (String) -> Unit, onDismiss: () -> Unit, onCreate: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New family tree") },
        text = {
            Column {
                Text("Next, choose where to keep it. A folder your sync app manages keeps it on all your devices.")
                OutlinedTextField(
                    value = name,
                    onValueChange = onName,
                    label = { Text("Name") },
                    placeholder = { Text("Family") },
                    singleLine = true,
                    modifier = Modifier.padding(top = 12.dp),
                )
            }
        },
        confirmButton = { TextButton(onClick = onCreate) { Text("Choose where") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
private fun Welcome(openFile: () -> Unit, newTree: () -> Unit, modifier: Modifier) {
    Column(
        modifier.padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text("Your family tree", style = MaterialTheme.typography.headlineSmall)
        Text(
            "Open a .bloodline file, or start a new tree. It can be in any folder, including " +
                "one your sync app keeps up to date.",
            textAlign = TextAlign.Center,
        )
        Button(onClick = openFile) { Text("Open a family tree") }
        OutlinedButton(onClick = newTree) { Text("Start a new tree") }
    }
}
