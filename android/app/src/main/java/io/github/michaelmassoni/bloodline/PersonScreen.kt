package io.github.michaelmassoni.bloodline

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.michaelmassoni.bloodline.core.Choices
import io.github.michaelmassoni.bloodline.core.NewRelative
import io.github.michaelmassoni.bloodline.core.PartnerInfo
import io.github.michaelmassoni.bloodline.core.PartnershipDate
import io.github.michaelmassoni.bloodline.core.PersonDetails
import io.github.michaelmassoni.bloodline.core.TextField

/** The Add buttons, as the desktop words them. */
val RelativeLabels = listOf(
    NewRelative.MOTHER to "Mother",
    NewRelative.FATHER to "Father",
    NewRelative.PARTNER to "Partner",
    NewRelative.EX_PARTNER to "Ex-partner",
    NewRelative.DAUGHTER to "Daughter",
    NewRelative.SON to "Son",
    NewRelative.SISTER to "Sister",
    NewRelative.BROTHER to "Brother",
)

/**
 * A person's details, edited in place like the desktop's sidebar: every change is one core edit
 * (one undo step), saved a moment later.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PersonScreen(
    model: TreeViewModel,
    details: PersonDetails,
    fresh: Boolean,
    state: TreeState,
    choices: Choices,
    snackbar: SnackbarHostState,
) {
    val id = details.id
    val editable = state.editable
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        uri?.let { model.setPhoto(id, it) }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = {
                    IconButton(onClick = model::back) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
                title = { Text(details.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                actions = {
                    UndoRedo(model, state)
                    IconButton(onClick = { menu = true }) {
                        Icon(Icons.Filled.MoreVert, contentDescription = "More")
                    }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(
                            text = { Text(if (details.isStart) "Starting person" else "Set as starting person") },
                            enabled = editable && !details.isStart,
                            onClick = {
                                menu = false
                                model.edit { it.setStartPerson(id); null }
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(if (details.isMe) "This is you" else "This is me") },
                            enabled = editable && !details.isMe,
                            onClick = {
                                menu = false
                                model.edit { it.setMe(id); null }
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("Delete person…") },
                            enabled = editable,
                            onClick = {
                                menu = false
                                confirmDelete = true
                            },
                        )
                    }
                },
            )
        },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        key(id) {
            Column(
                Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .imePadding()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp),
            ) {
                Header(details, state.photos[details.photo], editable,
                    onChoose = {
                        photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                    },
                    onRemove = { model.edit { it.removePhoto(id); null } },
                )
                if (editable) AddButtons(model, details)
                Form(model, details, fresh, editable, choices)
                Spacer(Modifier.height(32.dp))
            }
        }
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Delete ${details.name}?") },
            text = { Text("Their partnerships and parent links are removed too. You can undo this.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    model.deletePerson(id)
                }) { Text("Delete") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Cancel") } },
        )
    }
}

/** Undo and redo, labelled with what they would change. */
@Composable
fun UndoRedo(model: TreeViewModel, state: TreeState) {
    if (!state.editable) return
    val h = state.history
    IconButton(onClick = model::undo, enabled = h?.undo != null) {
        Icon(
            androidx.compose.ui.res.painterResource(R.drawable.ic_undo),
            contentDescription = h?.undo?.let { "Undo $it" } ?: "Undo",
        )
    }
    IconButton(onClick = model::redo, enabled = h?.redo != null) {
        Icon(
            androidx.compose.ui.res.painterResource(R.drawable.ic_redo),
            contentDescription = h?.redo?.let { "Redo $it" } ?: "Redo",
        )
    }
}

/** A round photo, or the person's initials on a tinted circle. */
@Composable
fun Avatar(initials: String, photo: ImageBitmap?, size: Dp, modifier: Modifier = Modifier) {
    Box(
        modifier
            .size(size)
            .clip(CircleShape)
            .background(MaterialTheme.colorScheme.secondaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        if (photo != null) {
            Image(photo, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        } else {
            Text(
                initials,
                style = if (size >= 64.dp) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onSecondaryContainer,
            )
        }
    }
}

@Composable
private fun Header(
    d: PersonDetails,
    photo: ImageBitmap?,
    editable: Boolean,
    onChoose: () -> Unit,
    onRemove: () -> Unit,
) {
    Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Avatar(d.initials, photo, 72.dp, Modifier.clickable(enabled = editable, onClick = onChoose))
        Column(Modifier.padding(start = 16.dp).weight(1f)) {
            Text(d.name, style = MaterialTheme.typography.titleLarge)
            if (d.subtitle.isNotEmpty()) {
                Text(d.subtitle, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (editable) {
                Row {
                    TextButton(onClick = onChoose) { Text(if (photo == null) "Add photo" else "Change photo") }
                    if (d.photo != null) TextButton(onClick = onRemove) { Text("Remove") }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AddButtons(model: TreeViewModel, d: PersonDetails) {
    SectionTitle("Add")
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for ((relative, label) in RelativeLabels) {
            FilledTonalButton(
                onClick = { model.addRelative(d.id, relative) },
                enabled = relative in d.canAdd,
            ) { Text(label) }
        }
        OutlinedButton(onClick = { model.pick(PickKind.Partner, d.id) }) { Text("Existing partner…") }
        OutlinedButton(
            onClick = { model.pick(PickKind.Parent, d.id) },
            enabled = d.canAddExistingParent,
        ) { Text("Existing parent…") }
    }
}

@Composable
private fun Form(
    model: TreeViewModel,
    d: PersonDetails,
    fresh: Boolean,
    editable: Boolean,
    choices: Choices,
) {
    val id = d.id
    val values = d.values.associate { it.field to it.value }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (fresh && editable) first.requestFocus() }

    @Composable
    fun field(
        label: String,
        f: TextField,
        type: KeyboardType = KeyboardType.Text,
        caps: KeyboardCapitalization = KeyboardCapitalization.Words,
        singleLine: Boolean = true,
        hint: String? = null,
        focus: FocusRequester? = null,
    ) = CommitField(
        label = label,
        value = values[f].orEmpty(),
        onCommit = { v -> model.edit { it.setText(id, f, v) } },
        enabled = editable,
        keyboardType = type,
        capitalization = caps,
        singleLine = singleLine,
        hint = hint,
        focusRequester = focus,
    )

    SectionTitle("Name")
    field("Given names", TextField.GIVEN, focus = first)
    field("Surname", TextField.SURNAME)
    field("Surname at birth", TextField.BIRTH_SURNAME)
    field("Given names at birth", TextField.BIRTH_GIVEN)
    field("Nickname", TextField.NICKNAME)
    field("Title", TextField.TITLE)
    field("Suffix", TextField.SUFFIX)

    SectionTitle("Life")
    ChoiceField("Gender", choices.genders, d.gender.toInt(), { g ->
        model.edit { it.setGender(id, g.toUInt()); null }
    }, enabled = editable)
    if (d.gender.toInt() == choices.genders.lastIndex) field("Gender description", TextField.GENDER_DESCRIPTION)
    field("Birth date", TextField.BIRTH_DATE, caps = KeyboardCapitalization.None, hint = choices.dateHint)
    field("Birth place", TextField.BIRTH_PLACE)
    SwitchRow("Deceased", d.deceased, editable) { on -> model.edit { it.setDeceased(id, on); null } }
    if (d.deceased) {
        field("Death date", TextField.DEATH_DATE, caps = KeyboardCapitalization.None)
        field("Death place", TextField.DEATH_PLACE)
        field("Cause of death", TextField.DEATH_CAUSE, caps = KeyboardCapitalization.Sentences)
        field("Burial date", TextField.BURIAL_DATE, caps = KeyboardCapitalization.None)
        field("Burial place", TextField.BURIAL_PLACE)
    }

    if (d.partners.isNotEmpty()) {
        SectionTitle("Partners")
        for (p in d.partners) key(p.partnership) { Partner(model, p, editable, choices) }
    }

    for (set in d.parentSets) {
        key(set.rank) {
            SectionTitle(set.heading)
            for (parent in set.parents) {
                ListItem(
                    headlineContent = { Text(parent.name) },
                    supportingContent = { Text(parent.role) },
                    modifier = Modifier.clickable { model.show(parent.person) },
                )
            }
            ChoiceField("Type", choices.parentKinds, set.kind.toInt(), { k ->
                model.edit { it.setParentKind(id, set.rank, k.toUInt()); null }
            }, enabled = editable)
            val order = d.birthOrder
            if (set.rank.toInt() == 1 && order != null) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Birth order", style = MaterialTheme.typography.bodyLarge)
                        Text(
                            if (order.canMoveEarlier || order.canMoveLater) order.text else "${order.text} · set by birth dates",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    IconButton(
                        onClick = { model.edit { it.moveInBirthOrder(id, true); null } },
                        enabled = editable && order.canMoveEarlier,
                    ) { Icon(Icons.Filled.KeyboardArrowUp, contentDescription = "Born earlier") }
                    IconButton(
                        onClick = { model.edit { it.moveInBirthOrder(id, false); null } },
                        enabled = editable && order.canMoveLater,
                    ) { Icon(Icons.Filled.KeyboardArrowDown, contentDescription = "Born later") }
                }
            }
        }
    }

    SectionTitle("Contact")
    field("Email", TextField.EMAIL, type = KeyboardType.Email, caps = KeyboardCapitalization.None)
    field("Mobile phone", TextField.MOBILE_PHONE, type = KeyboardType.Phone)
    field("Home phone", TextField.HOME_PHONE, type = KeyboardType.Phone)
    field("Work phone", TextField.WORK_PHONE, type = KeyboardType.Phone)
    field("Website", TextField.WEBSITE, type = KeyboardType.Uri, caps = KeyboardCapitalization.None)
    field("Address", TextField.ADDRESS, singleLine = false)

    SectionTitle("Biography")
    field("Profession", TextField.PROFESSION, caps = KeyboardCapitalization.Sentences)
    field("Company", TextField.COMPANY)
    field("Interests", TextField.INTERESTS, caps = KeyboardCapitalization.Sentences)
    field("Activities", TextField.ACTIVITIES, caps = KeyboardCapitalization.Sentences)

    SectionTitle("Notes")
    field("Notes", TextField.NOTES, caps = KeyboardCapitalization.Sentences, singleLine = false)

    if (d.custom.isNotEmpty()) {
        SectionTitle("Other details")
        for (c in d.custom) {
            key(c.field) {
                CommitField(
                    label = c.label,
                    value = c.value,
                    onCommit = { v -> model.edit { it.setCustom(id, c.field, v); null } },
                    enabled = editable,
                    capitalization = KeyboardCapitalization.Sentences,
                )
            }
        }
    }

    SectionTitle("Tree")
    ChoiceField(
        "Colour label", choices.colours, d.colour.toInt(), { c ->
            model.edit { it.setColour(id, c.toUInt()); null }
        },
        enabled = editable,
        hint = if (d.colourShown) null else "Shown when boxes are coloured by label",
    )
}

@Composable
private fun Partner(model: TreeViewModel, p: PartnerInfo, editable: Boolean, choices: Choices) {
    val pid = p.partnership
    OutlinedCard(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 4.dp)) {
            ListItem(
                headlineContent = { Text(p.name) },
                supportingContent = { Text(p.status) },
                modifier = Modifier.clickable { model.show(p.person) },
            )
            ChoiceField("Relationship", choices.partnershipKinds, p.kind.toInt(), { k ->
                model.edit { it.setPartnershipKind(pid, k.toUInt()); null }
            }, enabled = editable)
            SwitchRow("Current partner", p.current, editable) { on ->
                model.edit { it.setPartnershipCurrent(pid, on); null }
            }
            for ((label, which, value) in listOf(
                Triple("Start date", PartnershipDate.START, p.start),
                Triple("Marriage date", PartnershipDate.MARRIAGE, p.marriage),
                Triple("Divorce date", PartnershipDate.DIVORCE, p.divorce),
                Triple("End date", PartnershipDate.END, p.end),
            )) {
                CommitField(
                    label = label,
                    value = value,
                    onCommit = { v -> model.edit { it.setPartnershipDate(pid, which, v) } },
                    enabled = editable,
                    capitalization = KeyboardCapitalization.None,
                )
            }
            CommitField(
                label = "Marriage place",
                value = p.marriagePlace,
                onCommit = { v -> model.edit { it.setMarriagePlace(pid, v); null } },
                enabled = editable,
            )
            HorizontalDivider(Modifier.padding(top = 8.dp))
            Row {
                TextButton(onClick = { model.show(p.person) }) { Text("Show ${p.name}", maxLines = 1, overflow = TextOverflow.Ellipsis) }
                Spacer(Modifier.weight(1f))
                if (editable) {
                    TextButton(onClick = { model.edit { it.removePartnership(pid); null } }) {
                        Text("Remove", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled) { onChange(!checked) }
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onChange, enabled = enabled)
    }
}
