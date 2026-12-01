package io.github.michaelmassoni.bloodline

import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Home
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle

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

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BloodlineScreen(model: TreeViewModel) {
    val state by model.state.collectAsStateWithLifecycle()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { model.open(it) }
    }
    // Sync apps don't always know the Bloodline MIME type, so accept any file; the core checks.
    val openFile = { picker.launch(arrayOf("application/vnd.bloodline+zip", "application/zip", "*/*")) }
    val snackbar = remember { SnackbarHostState() }

    LaunchedEffect(state.error) {
        state.error?.let {
            snackbar.showSnackbar(it)
            model.dismissError()
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(state.name.ifEmpty { "Bloodline" }, maxLines = 1, overflow = TextOverflow.Ellipsis)
                },
                actions = {
                    if (state.layout != null) {
                        IconButton(onClick = model::goHome) {
                            Icon(Icons.Filled.Home, contentDescription = "Back to start")
                        }
                    }
                    TextButton(onClick = openFile) { Text("Open") }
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
                        onSelect = model::focus,
                        modifier = Modifier.fillMaxSize(),
                    )
                    Notices(state, Modifier.align(Alignment.TopCenter))
                }
                state.loading -> CircularProgressIndicator(Modifier.align(Alignment.Center))
                else -> Welcome(openFile, Modifier.align(Alignment.Center))
            }
        }
    }
}

/** A newer file shown read-only, or problems found in the file. */
@Composable
private fun Notices(state: TreeState, modifier: Modifier) {
    val lines = buildList {
        if (state.readOnly) add("Made by a newer Bloodline: view only.")
        if (state.issues.isNotEmpty()) {
            val n = state.issues.size
            add("This file has $n problem${if (n == 1) "" else "s"} to fix on the desktop.")
        }
    }
    if (lines.isEmpty()) return
    Surface(
        modifier.fillMaxWidth().padding(8.dp),
        color = MaterialTheme.colorScheme.secondaryContainer,
        shape = MaterialTheme.shapes.medium,
    ) {
        Column(Modifier.padding(12.dp)) { lines.forEach { Text(it) } }
    }
}

@Composable
private fun Welcome(openFile: () -> Unit, modifier: Modifier) {
    Column(
        modifier.padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text("Your family tree", style = MaterialTheme.typography.headlineSmall)
        Text(
            "Open a .bloodline file. It can be in any folder, including one your sync app " +
                "keeps up to date.",
            textAlign = TextAlign.Center,
        )
        Button(onClick = openFile) { Text("Open a family tree") }
    }
}
