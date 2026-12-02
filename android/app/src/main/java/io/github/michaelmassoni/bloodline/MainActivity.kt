package io.github.michaelmassoni.bloodline

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.BottomSheetScaffold
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SheetValue
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.material3.rememberBottomSheetScaffoldState
import androidx.compose.material3.rememberStandardBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.michaelmassoni.bloodline.core.Choices
import io.github.michaelmassoni.bloodline.core.ConflictInfo
import io.github.michaelmassoni.bloodline.core.choices
import kotlinx.coroutines.flow.filter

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

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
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
    // Material 3 Expressive: springy motion and its rounder shapes.
    MaterialExpressiveTheme(colorScheme = colours, motionScheme = MotionScheme.expressive(), content = content)
}

@Composable
fun BloodlineScreen(model: TreeViewModel) {
    val state by model.state.collectAsStateWithLifecycle()
    val pages by model.pages.collectAsStateWithLifecycle()
    val recent by model.recent.collectAsStateWithLifecycle()
    val choices = remember { choices() }
    val snackbar = remember { SnackbarHostState() }

    LaunchedEffect(state.message) {
        state.message?.let {
            model.messageShown()
            snackbar.showSnackbar(it)
        }
    }
    BackHandler(enabled = pages.size > 1) { model.back() }

    // The picker slides over the tree, which stays where it was underneath.
    val pick = pages.lastOrNull() as? Page.Pick
    var shownPick by remember { mutableStateOf(pick) }
    if (pick != null) shownPick = pick
    Box(Modifier.fillMaxSize()) {
        TreeScreen(model, state, pages, recent, choices, snackbar)
        AnimatedVisibility(
            visible = pick != null,
            enter = slideInVertically(MaterialTheme.motionScheme.defaultSpatialSpec()) { it / 6 } +
                fadeIn(MaterialTheme.motionScheme.defaultEffectsSpec()),
            exit = slideOutVertically(MaterialTheme.motionScheme.fastSpatialSpec()) { it / 6 } +
                fadeOut(MaterialTheme.motionScheme.fastEffectsSpec()),
        ) {
            shownPick?.let { PickerScreen(model, it) }
        }
    }

    state.conflicts?.let { ConflictDialog(it, model) }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun TreeScreen(
    model: TreeViewModel,
    state: TreeState,
    pages: List<Page>,
    recent: List<RecentTree>,
    choices: Choices,
    snackbar: SnackbarHostState,
) {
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

    // The sheet is pulled up exactly when a person page is open, whichever moved first: the
    // model (a tap, a new relative) or the user's finger (a swipe).
    val page = pages.lastOrNull { it is Page.Person } as Page.Person?
    val expanded = page != null
    val sheetState = rememberStandardBottomSheetState(
        initialValue = if (expanded) SheetValue.Expanded else SheetValue.PartiallyExpanded,
        skipHiddenState = true,
    )
    val focusManager = LocalFocusManager.current
    LaunchedEffect(expanded) {
        if (expanded) {
            sheetState.expand()
        } else {
            focusManager.clearFocus() // saves the field being typed in and hides the keyboard
            sheetState.partialExpand()
        }
    }
    val wanted by rememberUpdatedState(expanded)
    val focused by rememberUpdatedState(state.focus)
    LaunchedEffect(sheetState) {
        snapshotFlow { sheetState.currentValue to sheetState.isAnimationRunning }
            .filter { (_, moving) -> !moving }
            .collect { (value, _) ->
                when {
                    value == SheetValue.Expanded && !wanted -> focused?.let { model.show(it) }
                    value == SheetValue.PartiallyExpanded && wanted -> model.collapse()
                }
            }
    }
    val fadeInSpec = MaterialTheme.motionScheme.defaultEffectsSpec<Float>()
    val fadeOutSpec = MaterialTheme.motionScheme.fastEffectsSpec<Float>()
    var headerHeight by remember { mutableStateOf(96.dp) }
    val navigationBar = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    val person = state.focused.takeIf { state.layout != null }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    TreeSwitcher(
                        state = state,
                        recent = recent,
                        onOpen = { model.open(it, persist = false) },
                        onOpenFile = openFile,
                        onNew = { newName = "" },
                    )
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
                },
            )
        },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        // The sheet runs to the bottom of the screen, behind the navigation bar.
        BottomSheetScaffold(
            modifier = Modifier.padding(top = padding.calculateTopPadding()),
            scaffoldState = rememberBottomSheetScaffoldState(sheetState),
            sheetPeekHeight = if (person != null) headerHeight + navigationBar else 0.dp,
            sheetSwipeEnabled = person != null,
            sheetDragHandle = null,
            sheetContainerColor = MaterialTheme.colorScheme.surfaceContainerLow,
            sheetShadowElevation = 6.dp,
            sheetContent = {
                if (person != null) {
                    // A different person fades in; the same person's edits just update.
                    AnimatedContent(
                        targetState = person,
                        contentKey = { it.id },
                        transitionSpec = {
                            fadeIn(fadeInSpec) togetherWith fadeOut(fadeOutSpec)
                        },
                        label = "person",
                    ) { d ->
                        PersonSheet(
                            model = model,
                            d = d,
                            state = state,
                            choices = choices,
                            expanded = expanded,
                            fresh = page?.fresh == true && page.id == d.id,
                            onHeaderHeight = { headerHeight = it },
                        )
                    }
                }
            },
        ) {
            Box(Modifier.fillMaxSize()) {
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
                    }
                    state.loading -> LoadingIndicator(Modifier.align(Alignment.Center))
                    else -> Welcome(openFile, { newName = "" }, Modifier.align(Alignment.Center))
                }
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

/**
 * The tree's name, which opens a list of the trees opened before (with where each file is) and
 * the ways to open or start another.
 */
@Composable
private fun TreeSwitcher(
    state: TreeState,
    recent: List<RecentTree>,
    onOpen: (Uri) -> Unit,
    onOpenFile: () -> Unit,
    onNew: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier
                .offset(x = (-8).dp)
                .clip(MaterialTheme.shapes.large)
                .clickable { open = true }
                .padding(start = 8.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                state.name.ifEmpty { "Bloodline" },
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            Icon(Icons.Filled.ArrowDropDown, contentDescription = "Family trees")
        }
        DropdownMenu(
            expanded = open,
            onDismissRequest = { open = false },
            shape = MaterialTheme.shapes.large,
            modifier = Modifier.widthIn(min = 240.dp, max = 340.dp),
        ) {
            for (tree in recent) {
                val current = tree.uri == state.file
                DropdownMenuItem(
                    text = {
                        Column(Modifier.padding(vertical = 6.dp)) {
                            Text(tree.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                listOf(tree.file, tree.location).filter { it.isNotEmpty() }.joinToString(" · "),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    },
                    trailingIcon = if (current) {
                        { Icon(Icons.Filled.Check, contentDescription = "Open now") }
                    } else {
                        null
                    },
                    onClick = {
                        open = false
                        if (!current) onOpen(tree.uri)
                    },
                )
            }
            if (recent.isNotEmpty()) HorizontalDivider(Modifier.padding(vertical = 4.dp))
            DropdownMenuItem(text = { Text("Open…") }, onClick = { open = false; onOpenFile() })
            DropdownMenuItem(text = { Text("New family tree…") }, onClick = { open = false; onNew() })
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
                TextField(
                    value = name,
                    onValueChange = onName,
                    label = { Text("Name") },
                    placeholder = { Text("Family") },
                    singleLine = true,
                    shape = MaterialTheme.shapes.large,
                    colors = fieldColours(),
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
