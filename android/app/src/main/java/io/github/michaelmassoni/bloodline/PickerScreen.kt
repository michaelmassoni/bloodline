package io.github.michaelmassoni.bloodline

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.TextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import io.github.michaelmassoni.bloodline.core.ListedPerson

/** Finds someone by name or relationship: to show them, or to link them as a partner or parent. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PickerScreen(model: TreeViewModel, page: Page.Pick) {
    var query by remember { mutableStateOf("") }
    var people by remember { mutableStateOf<List<ListedPerson>>(emptyList()) }
    LaunchedEffect(query) { people = model.people(page, query) }
    val field = remember { FocusRequester() }
    LaunchedEffect(Unit) { field.requestFocus() }

    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = {
                    IconButton(onClick = model::back) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
                title = {
                    Text(
                        when (page.kind) {
                            PickKind.Search -> "Find someone"
                            PickKind.Partner -> "Choose a partner"
                            PickKind.Parent -> "Choose a parent"
                        },
                    )
                },
            )
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).imePadding()) {
            TextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("Name or relationship, like “aunt”") },
                leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
                singleLine = true,
                shape = CircleShape,
                colors = fieldColours(),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = {
                    people.firstOrNull()?.let { model.picked(page, it.id) }
                }),
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 8.dp)
                    .focusRequester(field),
            )
            if (people.isEmpty()) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
                    Text(
                        if (query.isBlank()) "Nobody to choose" else "Nobody matches “$query”",
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(24.dp),
                    )
                }
            }
            LazyColumn(Modifier.fillMaxSize()) {
                items(people, key = { it.id }) { p ->
                    ListItem(
                        headlineContent = { Text(p.name) },
                        supportingContent = if (p.detail.isNotEmpty()) ({ Text(p.detail) }) else null,
                        modifier = Modifier.clickable { model.picked(page, p.id) },
                    )
                }
            }
        }
    }
}
