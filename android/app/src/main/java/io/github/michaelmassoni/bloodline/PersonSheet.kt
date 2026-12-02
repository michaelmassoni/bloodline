package io.github.michaelmassoni.bloodline

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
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
 * The focused person, in the sheet under the tree. Resting at the bottom it shows who they are;
 * pulled up it shows their details, edited in place like the desktop's sidebar: every change is
 * one core edit (one undo step), saved a moment later.
 *
 * The header stays put while the details scroll beneath it; its height is reported through
 * [onHeaderHeight] so the sheet can rest showing exactly the header.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PersonSheet(
    model: TreeViewModel,
    d: PersonDetails,
    state: TreeState,
    choices: Choices,
    expanded: Boolean,
    fresh: Boolean,
    onHeaderHeight: (Dp) -> Unit,
) {
    val density = LocalDensity.current
    Column(Modifier.fillMaxWidth()) {
        Column(
            Modifier
                .fillMaxWidth()
                .onSizeChanged { onHeaderHeight(with(density) { it.height.toDp() }) },
        ) {
            BottomSheetDefaults.DragHandle(Modifier.align(Alignment.CenterHorizontally))
            Header(model, d, state, expanded)
        }
        Column(
            Modifier
                .weight(1f, fill = false)
                .windowInsetsPadding(WindowInsets.ime.union(WindowInsets.navigationBars))
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp),
        ) {
            Form(model, d, fresh, state.editable, choices)
            Spacer(Modifier.height(32.dp))
        }
    }
}

/** Undo and redo, labelled with what they would change. */
@Composable
fun UndoRedo(model: TreeViewModel, state: TreeState) {
    if (!state.editable) return
    val h = state.history
    IconButton(onClick = model::undo, enabled = h?.undo != null) {
        Icon(painterResource(R.drawable.ic_undo), contentDescription = h?.undo?.let { "Undo $it" } ?: "Undo")
    }
    IconButton(onClick = model::redo, enabled = h?.redo != null) {
        Icon(painterResource(R.drawable.ic_redo), contentDescription = h?.redo?.let { "Redo $it" } ?: "Redo")
    }
}

/** A round photo, or the person's initials on a tinted circle. */
@Composable
fun Avatar(initials: String, photo: ImageBitmap?, size: Dp, modifier: Modifier = Modifier) {
    Box(
        modifier
            .size(size)
            .clip(CircleShape)
            .background(MaterialTheme.colorScheme.primaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        if (photo != null) {
            Image(photo, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        } else {
            Text(
                initials,
                style = if (size >= 64.dp) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onPrimaryContainer,
            )
        }
    }
}

/** Who they are, adding relatives, and the person's menu. A tap opens or closes the details. */
@Composable
private fun Header(model: TreeViewModel, d: PersonDetails, state: TreeState, expanded: Boolean) {
    val id = d.id
    val editable = state.editable
    var adding by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }
    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        uri?.let { model.setPhoto(id, it) }
    }
    val choosePhoto = {
        photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
    }
    val avatar by animateDpAsState(
        if (expanded) 64.dp else 48.dp,
        MaterialTheme.motionScheme.defaultSpatialSpec(),
        label = "avatar",
    )

    Row(
        Modifier
            .fillMaxWidth()
            .clickable { if (expanded) model.collapse() else model.show(id) }
            .padding(start = 20.dp, end = 8.dp, bottom = 16.dp)
            // Room for the larger avatar, so the header (and where the sheet rests) keeps its height.
            .heightIn(min = 64.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Avatar(
            d.initials,
            state.photos[d.photo],
            avatar,
            Modifier.clickable(enabled = expanded && editable, onClick = choosePhoto),
        )
        Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            Text(d.name, style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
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
        if (editable) {
            Box {
                FilledTonalButton(onClick = { adding = true }) {
                    Icon(Icons.Filled.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                    Text("Add", Modifier.padding(start = 6.dp))
                }
                DropdownMenu(
                    expanded = adding,
                    onDismissRequest = { adding = false },
                    shape = MaterialTheme.shapes.large,
                ) {
                    for ((relative, label) in RelativeLabels) {
                        DropdownMenuItem(
                            text = { Text(label) },
                            enabled = relative in d.canAdd,
                            onClick = {
                                adding = false
                                model.addRelative(id, relative)
                            },
                        )
                    }
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text("Existing partner…") },
                        onClick = { adding = false; model.pick(PickKind.Partner, id) },
                    )
                    DropdownMenuItem(
                        text = { Text("Existing parent…") },
                        enabled = d.canAddExistingParent,
                        onClick = { adding = false; model.pick(PickKind.Parent, id) },
                    )
                }
            }
            Box {
                IconButton(onClick = { menu = true }) {
                    Icon(Icons.Filled.MoreVert, contentDescription = "More")
                }
                DropdownMenu(
                    expanded = menu,
                    onDismissRequest = { menu = false },
                    shape = MaterialTheme.shapes.large,
                ) {
                    DropdownMenuItem(
                        text = { Text(if (d.photo == null) "Add photo" else "Change photo") },
                        onClick = { menu = false; choosePhoto() },
                    )
                    if (d.photo != null) {
                        DropdownMenuItem(
                            text = { Text("Remove photo") },
                            onClick = { menu = false; model.edit { it.removePhoto(id); null } },
                        )
                    }
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text(if (d.isStart) "Starting person" else "Set as starting person") },
                        enabled = !d.isStart,
                        onClick = { menu = false; model.edit { it.setStartPerson(id); null } },
                    )
                    DropdownMenuItem(
                        text = { Text(if (d.isMe) "This is you" else "This is me") },
                        enabled = !d.isMe,
                        onClick = { menu = false; model.edit { it.setMe(id); null } },
                    )
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text("Delete person…", color = MaterialTheme.colorScheme.error) },
                        onClick = { menu = false; confirmDelete = true },
                    )
                }
            }
        }
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Delete ${d.name}?") },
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

private val ClearListItem @Composable get() = ListItemDefaults.colors(containerColor = Color.Transparent)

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

    Section("Name") {
        field("Given names", TextField.GIVEN, focus = first)
        field("Surname", TextField.SURNAME)
        field("Surname at birth", TextField.BIRTH_SURNAME)
        field("Given names at birth", TextField.BIRTH_GIVEN)
        field("Nickname", TextField.NICKNAME)
        field("Title", TextField.TITLE)
        field("Suffix", TextField.SUFFIX)
    }

    Section("Life") {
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
    }

    if (d.partners.isNotEmpty()) {
        Section("Partners") {
            d.partners.forEachIndexed { i, p ->
                key(p.partnership) {
                    if (i > 0) HorizontalDivider(Modifier.padding(vertical = 8.dp))
                    Partner(model, p, editable, choices)
                }
            }
        }
    }

    for (set in d.parentSets) {
        key(set.rank) {
            Section(set.heading) {
                for (parent in set.parents) {
                    ListItem(
                        headlineContent = { Text(parent.name) },
                        supportingContent = { Text(parent.role) },
                        trailingContent = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null) },
                        colors = ClearListItem,
                        modifier = Modifier.clip(MaterialTheme.shapes.large).clickable { model.show(parent.person) },
                    )
                }
                ChoiceField("Type", choices.parentKinds, set.kind.toInt(), { k ->
                    model.edit { it.setParentKind(id, set.rank, k.toUInt()); null }
                }, enabled = editable)
                val order = d.birthOrder
                if (set.rank.toInt() == 1 && order != null) {
                    Row(Modifier.padding(start = 4.dp, top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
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
    }

    Section("Contact") {
        field("Email", TextField.EMAIL, type = KeyboardType.Email, caps = KeyboardCapitalization.None)
        field("Mobile phone", TextField.MOBILE_PHONE, type = KeyboardType.Phone)
        field("Home phone", TextField.HOME_PHONE, type = KeyboardType.Phone)
        field("Work phone", TextField.WORK_PHONE, type = KeyboardType.Phone)
        field("Website", TextField.WEBSITE, type = KeyboardType.Uri, caps = KeyboardCapitalization.None)
        field("Address", TextField.ADDRESS, singleLine = false)
    }

    Section("Biography") {
        field("Profession", TextField.PROFESSION, caps = KeyboardCapitalization.Sentences)
        field("Company", TextField.COMPANY)
        field("Interests", TextField.INTERESTS, caps = KeyboardCapitalization.Sentences)
        field("Activities", TextField.ACTIVITIES, caps = KeyboardCapitalization.Sentences)
    }

    Section("Notes") {
        field("Notes", TextField.NOTES, caps = KeyboardCapitalization.Sentences, singleLine = false)
    }

    if (d.custom.isNotEmpty()) {
        Section("Other details") {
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
    }

    Section("Tree") {
        ChoiceField(
            "Colour label", choices.colours, d.colour.toInt(), { c ->
                model.edit { it.setColour(id, c.toUInt()); null }
            },
            enabled = editable,
            hint = if (d.colourShown) null else "Shown when boxes are coloured by label",
        )
    }
}

@Composable
private fun ColumnScope.Partner(model: TreeViewModel, p: PartnerInfo, editable: Boolean, choices: Choices) {
    val pid = p.partnership
    ListItem(
        headlineContent = { Text(p.name) },
        supportingContent = { Text(p.status) },
        trailingContent = { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = "Show ${p.name}") },
        colors = ClearListItem,
        modifier = Modifier.clip(MaterialTheme.shapes.large).clickable { model.show(p.person) },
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
    if (editable) {
        TextButton(
            onClick = { model.edit { it.removePartnership(pid); null } },
            modifier = Modifier.align(Alignment.End),
        ) { Text("Remove partnership", color = MaterialTheme.colorScheme.error) }
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.large)
            .clickable(enabled = enabled) { onChange(!checked) }
            .padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onChange, enabled = enabled)
    }
}
