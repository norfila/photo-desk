//! Keywords: a tree of names (Bauwerk > Turm) that photos are tagged with.
//!
//! A photo records its keywords in several XMP fields at once, because each
//! program reads its own. This module knows those fields and edits them in a
//! packet; `review_xmp.rs` puts the packet into the file.
//!
//! | Field | Holds | Written |
//! | --- | --- | --- |
//! | `dc:subject` | the names, flat | always |
//! | `digiKam:TagsList` | `Bauwerk/Turm` | always |
//! | `lr:hierarchicalSubject` | `Bauwerk|Turm` | always |
//! | `MicrosoftPhoto:LastKeywordXMP` | `Bauwerk/Turm` | where the photo has it |
//! | `mediapro:CatalogSets` | `Bauwerk|Turm` | where the photo has it |
//! | `acdsee:categories` | the tree as text | where the photo has it |
//!
//! A parent is listed as an entry of its own (Bauwerk beside Bauwerk/Turm), as
//! digiKam does. Rules the editing keeps:
//!
//! * **Nothing is lost.** Every field that is rewritten is read first; a
//!   keyword found in only one of them (or in the IPTC block) counts.
//! * **No change, no rewrite.** A change that leaves the photo's keywords as
//!   they are returns the packet as it was, byte for byte.
//! * **Entries stay where they are.** A field that changes keeps its
//!   remaining entries in their order and form; new ones follow.

use crate::review_xmp::{prefixes, property, refused, set_property, Refusal};
use quick_xml::events::Event;
use std::io;
use std::ops::Range;

/// A keyword with its parents, outermost first: `["Bauwerk", "Turm"]`.
pub type Path = Vec<String>;

/// A name as it may be stored: trimmed, not empty, and without the two
/// characters the fields use to separate a keyword from its parent.
pub fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && !name.contains(['/', '|'])).then(|| name.to_owned())
}

/// The keywords of one photo, in the order its fields list them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeywordSet {
    paths: Vec<Path>,
}

impl KeywordSet {
    pub fn paths(&self) -> &[Path] {
        &self.paths
    }
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
    pub fn contains(&self, path: &[String]) -> bool {
        self.paths.iter().any(|p| p == path)
    }
    /// Whether both hold the same keywords, in whatever order.
    pub fn same_keywords(&self, other: &Self) -> bool {
        self.paths.len() == other.paths.len() && self.paths.iter().all(|p| other.contains(p))
    }
    /// The keywords as they were listed, each as it stands (parents are not
    /// added): how a set kept on disk comes back.
    pub fn from_paths(paths: impl IntoIterator<Item = Path>) -> Self {
        let mut set = Self::default();
        paths.into_iter().for_each(|path| set.insert(path));
        set
    }
    /// Take a keyword as it stands, without its parents.
    fn insert(&mut self, path: Path) {
        if !path.is_empty() && !self.contains(&path) {
            self.paths.push(path);
        }
    }
    /// Give the photo a keyword. Its parents come with it, each as a keyword
    /// of its own. A keyword the photo already has is left as it is.
    pub fn add(&mut self, path: &[String]) {
        if self.contains(path) {
            return;
        }
        for length in 1..=path.len() {
            self.insert(path[..length].to_vec());
        }
    }
    /// Take a keyword from the photo, and with it the keywords below it.
    pub fn remove(&mut self, path: &[String]) {
        if !path.is_empty() {
            self.paths.retain(|p| !p.starts_with(path));
        }
    }
    /// The flat names, as `dc:subject` and the IPTC block list them: each
    /// keyword's own name, once.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self.paths.iter().filter_map(|p| p.last()) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }
    fn joined(&self, separator: char) -> Vec<String> {
        self.paths.iter().map(|p| p.join(&separator.to_string())).collect()
    }
}

/// One step of a change to a photo's keywords.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Give the keyword, and with it its parents.
    Add(Path),
    /// Take the keyword, and with it the keywords below it.
    Remove(Path),
    /// Put back exactly this keyword, without its parents (for undoing).
    Insert(Path),
    /// Take exactly this keyword and leave those below it (for undoing).
    Drop(Path),
}

/// Keywords to give to and take from a photo, applied in order to whatever
/// the photo has when it is written. Other keywords are left alone, so the
/// same change can go to many photos.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change(pub Vec<Step>);

impl Change {
    /// The steps that turn `after` back into `before`, exactly.
    pub fn back(before: &KeywordSet, after: &KeywordSet) -> Self {
        let gone = before.paths.iter().filter(|p| !after.contains(p)).cloned().map(Step::Insert);
        let come = after.paths.iter().filter(|p| !before.contains(p)).cloned().map(Step::Drop);
        Self(come.chain(gone).collect())
    }
    pub fn apply(&self, set: &mut KeywordSet) {
        for step in &self.0 {
            match step {
                Step::Add(path) => set.add(path),
                Step::Remove(path) => set.remove(path),
                Step::Insert(path) => set.insert(path.clone()),
                Step::Drop(path) => set.paths.retain(|p| p != path),
            }
        }
    }
}

/// The change that moves the keyword `old`, with those below it, to `new` in
/// a photo with these keywords. Each takes its new place and the new parents
/// come with it. A parent it leaves goes too, unless the photo has another
/// keyword below that parent: a parent is listed for its child, and the
/// child has gone elsewhere. Empty if the photo does not have `old`.
pub fn moved(set: &KeywordSet, old: &[String], new: &[String]) -> Change {
    let mut steps = Vec::new();
    for path in set.paths.iter().filter(|path| path.starts_with(old)) {
        let mut target = new.to_vec();
        target.extend_from_slice(&path[old.len()..]);
        steps.push(Step::Drop(path.clone()));
        steps.push(Step::Insert(target));
    }
    if steps.is_empty() || old.is_empty() {
        return Change::default();
    }
    if new.len() > 1 {
        steps.push(Step::Add(new[..new.len() - 1].to_vec()));
    }
    let mut after = set.clone();
    Change(steps.clone()).apply(&mut after);
    for length in (1..old.len()).rev() {
        let parent = &old[..length];
        let still_needed = new.starts_with(parent) || after.paths.iter().any(|path| path.len() > length && path.starts_with(parent));
        if !still_needed && after.contains(parent) {
            steps.push(Step::Drop(parent.to_vec()));
            after.paths.retain(|path| path != parent);
        }
    }
    Change(steps)
}

/// `existing` without what is not in `target`, then what `target` adds:
/// entries keep their place, new ones follow.
pub fn merged(existing: &[String], target: &[String]) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for item in existing.iter().filter(|item| target.contains(item)).chain(target) {
        if !list.contains(item) {
            list.push(item.clone());
        }
    }
    list
}

// ---------------------------------------------------------------------------
// The fields

/// A list field: where it lives and how it writes a keyword.
struct Field {
    namespace: &'static str,
    prefix: &'static str,
    name: &'static str,
    container: &'static str,
    /// Between a keyword and its parent; `None` for the flat names.
    separator: Option<char>,
    /// Added to a photo that lacks it; the others are only kept up to date.
    always: bool,
}

const SUBJECT: usize = 0;
const FIELDS: [Field; 5] = [
    Field {
        namespace: "http://purl.org/dc/elements/1.1/",
        prefix: "dc",
        name: "subject",
        container: "rdf:Bag",
        separator: None,
        always: true,
    },
    Field {
        namespace: "http://www.digikam.org/ns/1.0/",
        prefix: "digiKam",
        name: "TagsList",
        container: "rdf:Seq",
        separator: Some('/'),
        always: true,
    },
    Field {
        namespace: "http://ns.microsoft.com/photo/1.0/",
        prefix: "MicrosoftPhoto",
        name: "LastKeywordXMP",
        container: "rdf:Bag",
        separator: Some('/'),
        always: false,
    },
    Field {
        namespace: "http://ns.adobe.com/lightroom/1.0/",
        prefix: "lr",
        name: "hierarchicalSubject",
        container: "rdf:Bag",
        separator: Some('|'),
        always: true,
    },
    Field {
        namespace: "http://ns.iview-multimedia.com/mediapro/1.0/",
        prefix: "mediapro",
        name: "CatalogSets",
        container: "rdf:Bag",
        separator: Some('|'),
        always: false,
    },
];
const ACDSEE: (&str, &str, &str) = ("http://ns.acdsee.com/iptc/1.0/", "acdsee", "categories");

/// What the name of each keyword field looks like in a packet's text,
/// whatever its prefix: `:subject`, `:TagsList` and so on.
pub(crate) fn field_markers() -> Vec<String> {
    FIELDS.iter().map(|field| field.name).chain([ACDSEE.2]).map(|name| format!(":{name}")).collect()
}

impl Field {
    fn items(&self, set: &KeywordSet) -> Vec<String> {
        match self.separator {
            Some(separator) => set.joined(separator),
            None => set.names(),
        }
    }
}

/// A list field found in a packet.
struct Found {
    /// The whole element, from `<` of its start tag to `>` of its end tag.
    range: Range<usize>,
    items: Vec<Item>,
}
struct Item {
    /// The whole `rdf:li` element.
    range: Range<usize>,
    text: String,
}

/// What a packet holds of the fields, by position in `FIELDS`.
struct Packet {
    fields: [Option<Found>; FIELDS.len()],
    /// The `rdf:about` of the packet's first description, as written.
    about: String,
}

fn unreadable() -> io::Error {
    refused(Refusal::XmpUnreadable)
}

/// Find the list fields among the properties of the packet's descriptions.
/// A field that occurs twice is refused: which one counts is not ours to say.
fn scan(xml: &str) -> io::Result<Packet> {
    let names: Vec<Vec<String>> = FIELDS
        .iter()
        .map(|f| prefixes(xml, f.namespace, &[f.prefix]).iter().map(|p| format!("{p}:{}", f.name)).collect())
        .collect();
    let mut packet = Packet { fields: Default::default(), about: String::new() };
    let mut about_seen = false;
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<String> = Vec::new();
    // The field being read: its index, start and the depth of its element.
    let mut open: Option<(usize, usize, usize)> = None;
    let mut items: Vec<Item> = Vec::new();
    let mut item: Option<(usize, String)> = None;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|_| unreadable())?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(ref element) | Event::Empty(ref element) => {
                let empty = matches!(event, Event::Empty(_));
                let name = String::from_utf8_lossy(element.name().as_ref()).into_owned();
                let property = stack.len() <= 3
                    && stack.last().is_some_and(|n| n == "rdf:Description")
                    && stack.iter().rev().nth(1).is_some_and(|n| n == "rdf:RDF");
                if name == "rdf:Description"
                    && !about_seen
                    && stack.last().is_some_and(|n| n == "rdf:RDF")
                    && stack.len() <= 2
                {
                    about_seen = true;
                    for attribute in element.attributes().with_checks(false).flatten() {
                        if attribute.key.as_ref() == b"rdf:about" {
                            packet.about = String::from_utf8_lossy(&attribute.value).into_owned();
                        }
                    }
                }
                if property && open.is_none() {
                    if let Some(index) = names.iter().position(|n| n.contains(&name)) {
                        if packet.fields[index].is_some() {
                            return Err(unreadable());
                        }
                        if empty {
                            packet.fields[index] = Some(Found { range: before..after, items: Vec::new() });
                        } else {
                            open = Some((index, before, stack.len()));
                            items.clear();
                        }
                    }
                } else if open.is_some() && name == "rdf:li" && item.is_none() && !empty {
                    item = Some((before, String::new()));
                }
                if !empty {
                    stack.push(name);
                }
            }
            Event::End(_) => {
                let name = stack.pop().ok_or_else(unreadable)?;
                if name == "rdf:li" {
                    if let Some((start, text)) = item.take() {
                        items.push(Item { range: start..after, text: text.trim().to_owned() });
                    }
                }
                if let Some((index, start, depth)) = open {
                    if stack.len() == depth {
                        packet.fields[index] =
                            Some(Found { range: start..after, items: std::mem::take(&mut items) });
                        open = None;
                    }
                }
            }
            Event::Text(text) => {
                if let Some((_, value)) = item.as_mut() {
                    value.push_str(&text.xml10_content().map_err(|_| unreadable())?);
                }
            }
            Event::CData(text) => {
                if let Some((_, value)) = item.as_mut() {
                    value.push_str(&String::from_utf8_lossy(text.as_ref()));
                }
            }
            Event::GeneralRef(reference) => {
                if let Some((_, value)) = item.as_mut() {
                    match reference.resolve_char_ref() {
                        Ok(Some(character)) => value.push(character),
                        _ => {
                            let name = reference.decode().map_err(|_| unreadable())?;
                            value.push_str(
                                quick_xml::escape::resolve_predefined_entity(&name).ok_or_else(unreadable)?,
                            );
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(packet)
}

fn split(entry: &str, separator: char) -> Path {
    entry.split(separator).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// The keywords a packet's fields hold together with the flat names found
/// outside it. Hierarchies first, in their order. Then the flat names that
/// are not already some keyword's own name: one that names a parent in a
/// hierarchy is that parent, any other is a keyword without parents.
fn collect(packet: &Packet, categories: Option<&Categories>, flat: &[String]) -> KeywordSet {
    let mut set = KeywordSet::default();
    for (field, found) in FIELDS.iter().zip(&packet.fields) {
        if let (Some(separator), Some(found)) = (field.separator, found) {
            for item in &found.items {
                set.insert(split(&item.text, separator));
            }
        }
    }
    if let Some(categories) = categories {
        for path in categories.assigned() {
            set.insert(path);
        }
    }
    let subjects = packet.fields[SUBJECT].iter().flat_map(|found| found.items.iter().map(|item| &item.text));
    for name in subjects.chain(flat) {
        let name = name.trim();
        if name.is_empty() || set.paths.iter().any(|p| p.last().is_some_and(|last| last == name)) {
            continue;
        }
        let parent = set.paths.iter().find_map(|p| p.iter().position(|s| s == name).map(|at| p[..=at].to_vec()));
        set.insert(parent.unwrap_or_else(|| vec![name.to_owned()]));
    }
    set
}

/// The keywords in `packet` (which may be empty) and in `flat`, the names
/// found outside it. A packet that cannot be read counts as having none.
pub fn read(packet: &str, flat: &[String]) -> KeywordSet {
    match scan(packet) {
        Ok(scanned) => collect(&scanned, Categories::of(packet).ok().flatten().as_ref(), flat),
        Err(_) => collect(&Packet { fields: Default::default(), about: String::new() }, None, flat),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The field's element with its entries changed to `target`. Entries that
/// stay keep their bytes; so does everything around the entries.
fn rewritten(xml: &str, found: &Found, qualified: &str, container: &str, target: &[String]) -> String {
    let entry = |text: &String| match found.items.iter().find(|item| &item.text == text) {
        Some(item) => xml[item.range.clone()].to_owned(),
        None => format!("<rdf:li>{}</rdf:li>", escape(text)),
    };
    let (Some(first), Some(last)) = (found.items.first(), found.items.last()) else {
        let entries: Vec<String> = target.iter().map(entry).collect();
        return format!("<{qualified}> <{container}> {} </{container}> </{qualified}>", entries.join(" "));
    };
    let head = &xml[found.range.start..first.range.start];
    let tail = &xml[last.range.end..found.range.end];
    // Between two entries: what stands between the first two, or what
    // stands before the only one.
    let between = match found.items.get(1) {
        Some(second) => &xml[first.range.end..second.range.start],
        None => &head[head.rfind('>').map_or(0, |at| at + 1)..],
    };
    let entries: Vec<String> = target.iter().map(entry).collect();
    format!("{head}{}{tail}", entries.join(between))
}

/// Apply `change` to the keywords of `packet` and of `flat` (names found
/// outside the packet). Returns the edited packet, or `None` if the change
/// leaves the photo's keywords as they are, and the keywords the photo has
/// afterwards.
pub fn apply(packet: &str, change: &Change, flat: &[String]) -> io::Result<(Option<String>, KeywordSet)> {
    for step in &change.0 {
        let Step::Add(path) = step else { continue };
        if path.is_empty() || path.iter().any(|name| clean_name(name).as_deref() != Some(name.as_str())) {
            return Err(refused(Refusal::Name));
        }
    }
    if !packet.contains("</rdf:RDF>") {
        return Err(unreadable());
    }
    let scanned = scan(packet)?;
    let categories = Categories::of(packet)?;
    let before = collect(&scanned, categories.as_ref(), flat);
    let mut after = before.clone();
    change.apply(&mut after);
    if after.same_keywords(&before) {
        return Ok((None, before));
    }
    let mut xml = packet.to_owned();
    // Elements are replaced back to front, so earlier positions stay right.
    let mut replacements: Vec<(Range<usize>, String)> = Vec::new();
    let mut missing: Vec<&Field> = Vec::new();
    for (field, found) in FIELDS.iter().zip(&scanned.fields) {
        let target = field.items(&after);
        let Some(found) = found else {
            if field.always && !target.is_empty() {
                missing.push(field);
            }
            continue;
        };
        let existing: Vec<String> = found.items.iter().map(|item| item.text.clone()).collect();
        let target = merged(&existing, &target);
        if target == existing {
            continue;
        }
        if target.is_empty() {
            // The element goes, with the white space that led up to it.
            let start = xml[..found.range.start].trim_end().len();
            replacements.push((start..found.range.end, String::new()));
        } else {
            let qualified = xml[found.range.start + 1..]
                .split(|c: char| c == '>' || c == '/' || c.is_whitespace())
                .next()
                .unwrap_or_default()
                .to_owned();
            let container = match field.container {
                "rdf:Seq" if xml[found.range.clone()].contains("<rdf:Bag") => "rdf:Bag",
                "rdf:Bag" if xml[found.range.clone()].contains("<rdf:Seq") => "rdf:Seq",
                container => container,
            };
            replacements.push((found.range.clone(), rewritten(&xml, found, &qualified, container, &target)));
        }
    }
    replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, text) in replacements {
        xml.replace_range(range, &text);
    }
    // ACDSee's tree is rewritten only if it says something else than meant.
    if let Some(categories) = categories.filter(|c| {
        let assigned = c.assigned();
        assigned.len() != after.paths.len() || !assigned.iter().all(|path| after.contains(path))
    }) {
        let prefixes = prefixes(&xml, ACDSEE.0, &[ACDSEE.1]);
        let value = categories
            .with(&after)
            .map(|tree| escape(&tree.text()).replace('"', "&quot;").replace('\'', "&apos;"));
        set_property(&mut xml, &prefixes, ACDSEE.2, value.as_deref());
    }
    if !missing.is_empty() {
        let end = xml.rfind("</rdf:RDF>").ok_or_else(unreadable)?;
        let mut description = format!("<rdf:Description rdf:about=\"{}\"", scanned.about);
        for field in &missing {
            description.push_str(&format!("\n    xmlns:{}=\"{}\"", field.prefix, field.namespace));
        }
        description.push('>');
        for field in &missing {
            let (qualified, container) = (format!("{}:{}", field.prefix, field.name), field.container);
            description.push_str(&format!("\n   <{qualified}>\n    <{container}>"));
            for item in field.items(&after) {
                description.push_str(&format!("\n     <rdf:li>{}</rdf:li>", escape(&item)));
            }
            description.push_str(&format!("\n    </{container}>\n   </{qualified}>"));
        }
        description.push_str("\n  </rdf:Description>\n ");
        xml.insert_str(end, &description);
    }
    // What was written must read back as what was meant.
    let written = collect(&scan(&xml)?, Categories::of(&xml)?.as_ref(), &[]);
    if !written.same_keywords(&after) {
        return Err(unreadable());
    }
    Ok((Some(xml), after))
}

// ---------------------------------------------------------------------------
// ACDSee's categories: the tree as one piece of text

/// `<Categories><Category Assigned="1">Bauwerk<Category Assigned="1">Turm
/// </Category></Category></Categories>`, kept as one XMP text value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Categories {
    children: Vec<Category>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Category {
    name: String,
    assigned: bool,
    children: Vec<Category>,
}

impl Categories {
    /// The packet's categories, if it has the field.
    fn of(xml: &str) -> io::Result<Option<Self>> {
        let prefixes = prefixes(xml, ACDSEE.0, &[ACDSEE.1]);
        let Some(value) = property(xml, &prefixes, ACDSEE.2) else {
            return Ok(None);
        };
        let text = quick_xml::escape::unescape(&value).map_err(|_| unreadable())?;
        Self::parse(&text).map(Some)
    }
    fn parse(text: &str) -> io::Result<Self> {
        let mut reader = quick_xml::Reader::from_str(text);
        reader.config_mut().trim_text(false);
        let mut root = Category::default();
        // The path of child positions to the category being read.
        let mut at: Vec<usize> = Vec::new();
        let mut inside = false;
        fn node<'a>(root: &'a mut Category, at: &[usize]) -> &'a mut Category {
            at.iter().fold(root, |node, &index| &mut node.children[index])
        }
        loop {
            match reader.read_event().map_err(|_| unreadable())? {
                Event::Start(element) if element.name().as_ref() == b"Categories" && !inside => inside = true,
                Event::Start(element) if element.name().as_ref() == b"Category" && inside => {
                    let mut assigned = false;
                    for attribute in element.attributes().with_checks(false).flatten() {
                        if attribute.key.as_ref() == b"Assigned" {
                            assigned = attribute.value.as_ref() == b"1";
                        }
                    }
                    let parent = node(&mut root, &at);
                    parent.children.push(Category { name: String::new(), assigned, children: Vec::new() });
                    at.push(parent.children.len() - 1);
                }
                Event::End(element) if element.name().as_ref() == b"Category" => {
                    at.pop().ok_or_else(unreadable)?;
                }
                Event::End(_) | Event::Eof => break,
                Event::Text(text) if !at.is_empty() => {
                    let node = node(&mut root, &at);
                    // A category's name stands before its children.
                    if node.children.is_empty() {
                        node.name.push_str(&text.xml10_content().map_err(|_| unreadable())?);
                    }
                }
                Event::GeneralRef(reference) if !at.is_empty() => {
                    let node = node(&mut root, &at);
                    if node.children.is_empty() {
                        match reference.resolve_char_ref() {
                            Ok(Some(character)) => node.name.push(character),
                            _ => {
                                let name = reference.decode().map_err(|_| unreadable())?;
                                node.name.push_str(
                                    quick_xml::escape::resolve_predefined_entity(&name).ok_or_else(unreadable)?,
                                );
                            }
                        }
                    }
                }
                Event::Start(_) | Event::Empty(_) => return Err(unreadable()),
                _ => {}
            }
        }
        if !inside || !at.is_empty() {
            return Err(unreadable());
        }
        fn tidy(node: &mut Category) {
            node.name = node.name.trim().to_owned();
            node.children.iter_mut().for_each(tidy);
        }
        tidy(&mut root);
        Ok(Self { children: root.children })
    }
    /// The keywords the tree marks as given to the photo.
    fn assigned(&self) -> Vec<Path> {
        fn walk(nodes: &[Category], parents: &mut Path, found: &mut Vec<Path>) {
            for node in nodes {
                parents.push(node.name.clone());
                if node.assigned && !node.name.is_empty() {
                    found.push(parents.clone());
                }
                walk(&node.children, parents, found);
                parents.pop();
            }
        }
        let mut found = Vec::new();
        walk(&self.children, &mut Vec::new(), &mut found);
        found
    }
    /// The tree for `set`: categories that stay keep their place, new ones
    /// follow their siblings. `None` when no keyword is left.
    fn with(&self, set: &KeywordSet) -> Option<Self> {
        fn keep(nodes: &[Category], parents: &mut Path, set: &KeywordSet) -> Vec<Category> {
            let mut kept = Vec::new();
            for node in nodes {
                parents.push(node.name.clone());
                let children = keep(&node.children, parents, set);
                let assigned = set.contains(parents);
                if assigned || !children.is_empty() {
                    kept.push(Category { name: node.name.clone(), assigned, children });
                }
                parents.pop();
            }
            kept
        }
        let mut tree = Self { children: keep(&self.children, &mut Vec::new(), set) };
        for path in set.paths() {
            let mut nodes = &mut tree.children;
            for (depth, name) in path.iter().enumerate() {
                let index = match nodes.iter().position(|node| &node.name == name) {
                    Some(index) => index,
                    None => {
                        nodes.push(Category { name: name.clone(), assigned: false, children: Vec::new() });
                        nodes.len() - 1
                    }
                };
                if depth + 1 == path.len() {
                    nodes[index].assigned = true;
                }
                nodes = &mut nodes[index].children;
            }
        }
        (!tree.children.is_empty()).then_some(tree)
    }
    fn text(&self) -> String {
        fn write(nodes: &[Category], text: &mut String) {
            for node in nodes {
                text.push_str(&format!(
                    "<Category Assigned=\"{}\">{}",
                    u8::from(node.assigned),
                    escape(&node.name)
                ));
                write(&node.children, text);
                text.push_str("</Category>");
            }
        }
        let mut text = String::from("<Categories>");
        write(&self.children, &mut text);
        text.push_str("</Categories>");
        text
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn path(text: &str) -> Path {
        text.split('/').map(str::to_owned).collect()
    }
    pub(crate) fn set(paths: &[&str]) -> KeywordSet {
        KeywordSet { paths: paths.iter().map(|p| path(p)).collect() }
    }
    pub(crate) fn add(paths: &[&str]) -> Change {
        Change(paths.iter().map(|p| Step::Add(path(p))).collect())
    }
    /// A change that changes something: the packet and the keywords after it.
    fn applied(packet: &str, change: &Change, flat: &[String]) -> (String, KeywordSet) {
        let (updated, keywords) = apply(packet, change, flat).unwrap();
        (updated.expect("the change should have edited the packet"), keywords)
    }
    pub(crate) fn remove(paths: &[&str]) -> Change {
        Change(paths.iter().map(|p| Step::Remove(path(p))).collect())
    }

    fn after_move(photo: &[&str], old: &str, new: &str) -> Vec<String> {
        let mut keywords = set(photo);
        let change = moved(&keywords, &path(old), &path(new));
        change.apply(&mut keywords);
        keywords.paths().iter().map(|p| p.join("/")).collect()
    }

    #[test]
    fn a_moved_keyword_takes_its_children_and_new_parents_and_leaves_its_old_group() {
        // Into a group: the group comes with it.
        assert_eq!(after_move(&["Turm", "Wald"], "Turm", "Bauwerk/Turm"), ["Wald", "Bauwerk/Turm", "Bauwerk"]);
        // Out of a group to the top: the group was there for it alone.
        assert_eq!(after_move(&["Bauwerk", "Bauwerk/Turm"], "Bauwerk/Turm", "Turm"), ["Turm"]);
        // A group the photo has another keyword in stays.
        assert_eq!(
            after_move(&["Bauwerk", "Bauwerk/Turm", "Bauwerk/Halle"], "Bauwerk/Turm", "Natur/Turm"),
            ["Bauwerk", "Bauwerk/Halle", "Natur/Turm", "Natur"]
        );
        // Deeper in the same group: the group is still its parent.
        assert_eq!(
            after_move(&["Bauwerk", "Bauwerk/Turm", "Bauwerk/Turm/Alt"], "Bauwerk/Turm", "Bauwerk/Sakral/Turm"),
            ["Bauwerk", "Bauwerk/Sakral/Turm", "Bauwerk/Sakral/Turm/Alt", "Bauwerk/Sakral"]
        );
        // Where the photo has the new place already, the two become one.
        assert_eq!(after_move(&["Ort", "Ort/See", "See"], "Ort/See", "See"), ["See"]);
        // A photo without the keyword is left alone.
        assert!(moved(&set(&["Wald"]), &path("Turm"), &path("Bauwerk/Turm")).0.is_empty());
        // Taking the change back restores the photo exactly.
        let before = set(&["Bauwerk", "Bauwerk/Turm", "Wald"]);
        let mut photo = before.clone();
        moved(&photo, &path("Bauwerk/Turm"), &path("Natur/Turm")).apply(&mut photo);
        let mut back = photo.clone();
        Change::back(&before, &photo).apply(&mut back);
        assert!(back.same_keywords(&before));
    }

    /// A packet laid out as digiKam leaves a Lightroom export: one line, one
    /// description with every namespace, the categories as an attribute, the
    /// keyword fields after other content, then padding.
    pub(crate) fn digikam(tags: &[&str], categories: &str) -> String {
        let list = |container: &str, items: Vec<String>| {
            let items: Vec<String> = items.iter().map(|i| format!("<rdf:li>{i}</rdf:li>")).collect();
            format!("<{container}> {} </{container}>", items.join(" "))
        };
        let last = |tag: &&str| tag.rsplit('/').next().unwrap().to_owned();
        let slash = |tag: &&str| (*tag).to_owned();
        let pipe = |tag: &&str| tag.replace('/', "|");
        format!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?> <x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"XMP Core 4.4.0-Exiv2\"> <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"> <rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:acdsee=\"http://ns.acdsee.com/iptc/1.0/\" xmlns:digiKam=\"http://www.digikam.org/ns/1.0/\" xmlns:MicrosoftPhoto=\"http://ns.microsoft.com/photo/1.0/\" xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\" xmlns:mediapro=\"http://ns.iview-multimedia.com/mediapro/1.0/\" xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" xmp:Rating=\"3\" dc:format=\"image/jpeg\" acdsee:categories=\"{categories}\" crs:HasCrop=\"False\"> <dc:subject> {} </dc:subject> <crs:Look> <rdf:Description crs:Name=\"Adobe Color\"> <crs:Group> <rdf:Alt> <rdf:li xml:lang=\"x-default\">Profiles</rdf:li> </rdf:Alt> </crs:Group> </rdf:Description> </crs:Look> <digiKam:TagsList> {} </digiKam:TagsList> <MicrosoftPhoto:LastKeywordXMP> {} </MicrosoftPhoto:LastKeywordXMP> <lr:hierarchicalSubject> {} </lr:hierarchicalSubject> <mediapro:CatalogSets> {} </mediapro:CatalogSets> </rdf:Description> </rdf:RDF> </x:xmpmeta>{}<?xpacket end=\"w\"?>",
            list("rdf:Bag", tags.iter().map(last).collect()),
            list("rdf:Seq", tags.iter().map(slash).collect()),
            list("rdf:Bag", tags.iter().map(slash).collect()),
            list("rdf:Bag", tags.iter().map(pipe).collect()),
            list("rdf:Bag", tags.iter().map(pipe).collect()),
            " ".repeat(2049),
        )
    }
    pub(crate) const BIRDS: &str = "&lt;Categories&gt;&lt;Category Assigned=&quot;1&quot;&gt;Bauwerk&lt;Category Assigned=&quot;1&quot;&gt;Scheune&lt;/Category&gt;&lt;Category Assigned=&quot;1&quot;&gt;Leuchtturm&lt;/Category&gt;&lt;/Category&gt;&lt;/Categories&gt;";
    pub(crate) const BIRD_TAGS: [&str; 3] = ["Bauwerk/Leuchtturm", "Bauwerk", "Bauwerk/Scheune"];

    /// A packet as Lightroom writes it: lines, indentation, no digiKam fields.
    fn lightroom(subjects: &[&str], hierarchy: &[&str]) -> String {
        let list = |items: &[&str]| -> String {
            items.iter().map(|i| format!("\n     <rdf:li>{i}</rdf:li>")).collect()
        };
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Adobe XMP Core 7.0-c000\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"\n    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n    xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\"\n   dc:format=\"image/jpeg\">\n   <dc:subject>\n    <rdf:Bag>{}\n    </rdf:Bag>\n   </dc:subject>\n   <lr:hierarchicalSubject>\n    <rdf:Bag>{}\n    </rdf:Bag>\n   </lr:hierarchicalSubject>\n  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n",
            list(subjects),
            list(hierarchy)
        )
    }
    const BARE: &str = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\"\n    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n   xmp:Rating=\"2\"/>\n </rdf:RDF>\n</x:xmpmeta>\n";

    #[test]
    fn a_keyword_brings_its_parents_and_takes_its_children() {
        let mut keywords = KeywordSet::default();
        keywords.add(&path("Bauwerk/Halle/Scheune"));
        assert_eq!(keywords, set(&["Bauwerk", "Bauwerk/Halle", "Bauwerk/Halle/Scheune"]));
        keywords.add(&path("Bauwerk/Turm"));
        keywords.add(&path("Wald"));
        assert_eq!(keywords.names(), ["Bauwerk", "Halle", "Scheune", "Turm", "Wald"]);
        keywords.remove(&path("Bauwerk/Halle"));
        assert_eq!(keywords, set(&["Bauwerk", "Bauwerk/Turm", "Wald"]));
        keywords.remove(&path("Bauwerk"));
        assert_eq!(keywords, set(&["Wald"]));
        // The same name under two parents is one flat name.
        assert_eq!(set(&["Tier/Jung", "Pflanze/Jung"]).names(), ["Jung"]);
        assert_eq!(clean_name("  Turm "), Some("Turm".into()));
        assert_eq!(clean_name("Schwarz/Weiß"), None);
        assert_eq!(clean_name("a|b"), None);
        assert_eq!(clean_name("  "), None);
    }

    #[test]
    fn a_change_can_be_taken_back_exactly() {
        // A child without its parent, as Lightroom lists it.
        let before = set(&["Bauwerk/Turm", "Wald"]);
        let mut after = before.clone();
        Change(vec![Step::Add(path("Bauwerk/Halle")), Step::Remove(path("Wald"))]).apply(&mut after);
        assert_eq!(after, set(&["Bauwerk/Turm", "Bauwerk", "Bauwerk/Halle"]));
        let mut restored = after.clone();
        Change::back(&before, &after).apply(&mut restored);
        assert!(restored.same_keywords(&before), "{restored:?}");
        // Taking the parent back leaves the child that was there before.
        assert!(restored.contains(&path("Bauwerk/Turm")) && !restored.contains(&path("Bauwerk")));
    }

    #[test]
    fn digikams_fields_are_read_as_one_tree_in_their_order() {
        let packet = digikam(&BIRD_TAGS, BIRDS);
        assert_eq!(read(&packet, &[]), set(&BIRD_TAGS));
        // The IPTC names say the same and add nothing.
        let flat = ["Leuchtturm".to_owned(), "Bauwerk".into(), "Scheune".into()];
        assert_eq!(read(&packet, &flat), set(&BIRD_TAGS));
        assert_eq!(read(BARE, &[]), KeywordSet::default());
        assert_eq!(read("", &[]), KeywordSet::default());
        assert_eq!(read("not xml <<", &["Wald".into()]), set(&["Wald"]));
    }

    #[test]
    fn a_keyword_found_in_only_one_place_still_counts() {
        // Only flat names, as Explorer or a phone writes them.
        let packet = lightroom(&["Wald", "Herbst"], &[]);
        assert_eq!(read(&packet, &[]), set(&["Wald", "Herbst"]));
        // Lightroom: the hierarchy, and the parent's name among the flat ones.
        let packet = lightroom(&["Bauwerk", "Turm", "Wald"], &["Bauwerk|Turm"]);
        assert_eq!(read(&packet, &[]), set(&["Bauwerk/Turm", "Bauwerk", "Wald"]));
        // A flat name that is a parent further down stays under its own parent.
        let packet = lightroom(&["Scheune", "Halle", "Bauwerk"], &["Bauwerk|Halle|Scheune"]);
        assert_eq!(read(&packet, &[]), set(&["Bauwerk/Halle/Scheune", "Bauwerk/Halle", "Bauwerk"]));
        // Only in the IPTC block.
        assert_eq!(read(BARE, &["Wald".into()]), set(&["Wald"]));
        // Only in ACDSee's tree.
        let packet = digikam(&["Bauwerk"], BIRDS);
        assert_eq!(read(&packet, &[]), set(&["Bauwerk", "Bauwerk/Scheune", "Bauwerk/Leuchtturm"]));
        // A write keeps them all: the lone names join the other fields.
        let packet = lightroom(&["Bauwerk", "Turm", "Wald"], &["Bauwerk|Turm"]);
        let (updated, keywords) = applied(&packet, &add(&["See"]), &["Ufer".into()]);
        assert_eq!(keywords, set(&["Bauwerk/Turm", "Bauwerk", "Wald", "Ufer", "See"]));
        assert_eq!(read(&updated, &[]), keywords);
        for entry in ["<rdf:li>Bauwerk|Turm</rdf:li>", "<rdf:li>Ufer</rdf:li>", "<rdf:li>Bauwerk/Turm</rdf:li>"] {
            assert!(updated.contains(entry), "{entry}");
        }
    }

    #[test]
    fn a_change_that_changes_nothing_returns_the_packet_as_it_was() {
        for packet in [
            digikam(&BIRD_TAGS, BIRDS),
            lightroom(&["Bauwerk", "Turm"], &["Bauwerk|Turm"]),
            lightroom(&["Turm"], &["Bauwerk|Turm"]),
            BARE.to_owned(),
        ] {
            let had = read(&packet, &[]);
            for change in [
                Change::default(),
                Change(had.paths().iter().cloned().map(Step::Add).collect()),
                remove(&["Nicht/Vorhanden"]),
            ] {
                let (updated, keywords) = apply(&packet, &change, &[]).unwrap();
                assert_eq!(updated, None);
                assert_eq!(keywords, had);
            }
        }
    }

    #[test]
    fn adding_a_keyword_touches_only_the_entries() {
        let packet = digikam(&BIRD_TAGS, BIRDS);
        let (updated, keywords) = applied(&packet, &add(&["Bauwerk/Mühle"]), &[]);
        assert_eq!(keywords, set(&["Bauwerk/Leuchtturm", "Bauwerk", "Bauwerk/Scheune", "Bauwerk/Mühle"]));
        // Exactly the packet digiKam would have left with that keyword at
        // the end of each list and of ACDSee's tree.
        let expected = digikam(
            &["Bauwerk/Leuchtturm", "Bauwerk", "Bauwerk/Scheune", "Bauwerk/Mühle"],
            &BIRDS.replace(
                "&lt;/Category&gt;&lt;/Category&gt;&lt;/Categories&gt;",
                "&lt;/Category&gt;&lt;Category Assigned=&quot;1&quot;&gt;Mühle&lt;/Category&gt;&lt;/Category&gt;&lt;/Categories&gt;",
            ),
        );
        assert_eq!(updated, expected);
        // A new tree beside the old one; parents come first.
        let (updated, keywords) = applied(&packet, &add(&["Ort/See/Ufer"]), &[]);
        assert_eq!(read(&updated, &[]), keywords);
        assert!(updated.contains("<rdf:li>Bauwerk/Scheune</rdf:li> <rdf:li>Ort</rdf:li> <rdf:li>Ort/See</rdf:li> <rdf:li>Ort/See/Ufer</rdf:li> </rdf:Seq>"));
        assert!(updated.contains("<rdf:li>Scheune</rdf:li> <rdf:li>Ort</rdf:li> <rdf:li>See</rdf:li> <rdf:li>Ufer</rdf:li> </rdf:Bag> </dc:subject>"));
        assert!(updated.contains("<rdf:li>Ort|See|Ufer</rdf:li> </rdf:Bag> </mediapro:CatalogSets>"));
    }

    #[test]
    fn removing_keywords_keeps_the_others_in_place_and_the_last_takes_the_fields() {
        let packet = digikam(&BIRD_TAGS, BIRDS);
        let (updated, keywords) = applied(&packet, &remove(&["Bauwerk/Leuchtturm"]), &[]);
        assert_eq!(keywords, set(&["Bauwerk", "Bauwerk/Scheune"]));
        let expected = digikam(
            &["Bauwerk", "Bauwerk/Scheune"],
            &BIRDS.replace("&lt;Category Assigned=&quot;1&quot;&gt;Leuchtturm&lt;/Category&gt;", ""),
        );
        assert_eq!(updated, expected);
        // Taking the parent takes its children: no keyword is left.
        let (emptied, keywords) = applied(&packet, &remove(&["Bauwerk"]), &[]);
        assert!(keywords.is_empty());
        for gone in ["dc:subject>", "TagsList", "LastKeywordXMP", "hierarchicalSubject", "CatalogSets", "acdsee:categories"] {
            assert!(!emptied.contains(gone), "{gone}");
        }
        // Everything else is as it was.
        assert!(emptied.contains("crs:HasCrop=\"False\"> <crs:Look> <rdf:Description crs:Name=\"Adobe Color\">"));
        assert!(emptied.contains("</crs:Look> </rdf:Description> </rdf:RDF> </x:xmpmeta>"));
        assert!(emptied.contains("xmp:Rating=\"3\" dc:format=\"image/jpeg\" crs:HasCrop"));
        assert_eq!(read(&emptied, &[]), KeywordSet::default());
        crate::review_xmp::validate(&emptied).unwrap();
    }

    #[test]
    fn a_photo_tagged_for_the_first_time_gets_the_three_standard_fields() {
        let (updated, keywords) = applied(BARE, &add(&["Bauwerk/Turm", "Wald & Wiese"]), &[]);
        assert_eq!(keywords, set(&["Bauwerk", "Bauwerk/Turm", "Wald & Wiese"]));
        assert_eq!(read(&updated, &[]), keywords);
        crate::review_xmp::validate(&updated).unwrap();
        assert!(updated.starts_with(&BARE[..BARE.find(" </rdf:RDF>").unwrap()]), "the rest stays");
        for expected in [
            "<rdf:Description rdf:about=\"\"\n    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n    xmlns:digiKam=\"http://www.digikam.org/ns/1.0/\"\n    xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\">",
            "<dc:subject>\n    <rdf:Bag>\n     <rdf:li>Bauwerk</rdf:li>\n     <rdf:li>Turm</rdf:li>\n     <rdf:li>Wald &amp; Wiese</rdf:li>\n    </rdf:Bag>",
            "<digiKam:TagsList>\n    <rdf:Seq>\n     <rdf:li>Bauwerk</rdf:li>\n     <rdf:li>Bauwerk/Turm</rdf:li>",
            "<rdf:li>Bauwerk|Turm</rdf:li>",
        ] {
            assert!(updated.contains(expected), "{expected}\n{updated}");
        }
        for never_added in ["MicrosoftPhoto", "mediapro", "acdsee"] {
            assert!(!updated.contains(never_added), "{never_added}");
        }
        // Lightroom's layout keeps its lines and indentation.
        let packet = lightroom(&["Turm"], &["Bauwerk|Turm"]);
        let (updated, _) = applied(&packet, &add(&["Wald"]), &[]);
        // What the photo had is not rearranged: no parent is added to it.
        assert!(updated.contains("     <rdf:li>Turm</rdf:li>\n     <rdf:li>Wald</rdf:li>\n    </rdf:Bag>\n   </dc:subject>"));
        assert!(updated.contains("     <rdf:li>Bauwerk|Turm</rdf:li>\n     <rdf:li>Wald</rdf:li>\n    </rdf:Bag>\n   </lr:hierarchicalSubject>"));
        assert!(updated.contains("<rdf:li>Bauwerk/Turm</rdf:li>\n     <rdf:li>Wald</rdf:li>\n    </rdf:Seq>"), "the third field is added");
    }

    #[test]
    fn names_with_markup_characters_survive_and_separators_are_refused() {
        let (updated, keywords) = applied(BARE, &add(&["A<B> & \"C\""]), &[]);
        assert!(updated.contains("<rdf:li>A&lt;B&gt; &amp; \"C\"</rdf:li>"));
        assert_eq!(read(&updated, &[]), keywords);
        let packet = digikam(&["Bauwerk"], "&lt;Categories&gt;&lt;Category Assigned=&quot;1&quot;&gt;Bauwerk&lt;/Category&gt;&lt;/Categories&gt;");
        let (updated, keywords) = applied(&packet, &add(&["Tom & \"Jerry\" <3"]), &[]);
        assert_eq!(read(&updated, &[]), keywords);
        assert!(updated.contains("&lt;Category Assigned=&quot;1&quot;&gt;Tom &amp;amp; &quot;Jerry&quot; &amp;lt;3&lt;/Category&gt;"));
        crate::review_xmp::validate(&updated).unwrap();
        for bad in [vec!["a/b".to_owned()], vec!["a|b".into()], vec![" ".into()], vec![]] {
            assert!(apply(BARE, &Change(vec![Step::Add(bad)]), &[]).is_err());
        }
    }

    #[test]
    fn what_is_not_understood_is_refused() {
        assert!(apply("<x:xmpmeta>no rdf</x:xmpmeta>", &add(&["Wald"]), &[]).is_err());
        assert!(apply("<rdf:RDF><rdf:Description></rdf:RDF>", &add(&["Wald"]), &[]).is_err());
        // The same field twice.
        let twice = lightroom(&["Turm"], &[]).replace(
            "   <lr:hierarchicalSubject>",
            "   <dc:subject><rdf:Bag><rdf:li>Wald</rdf:li></rdf:Bag></dc:subject>\n   <lr:hierarchicalSubject>",
        );
        assert!(apply(&twice, &add(&["See"]), &[]).is_err());
        // A list inside another program's own structure is not a keyword field.
        let nested = BARE.replace(
            "xmp:Rating=\"2\"/>",
            "xmp:Rating=\"2\"><xmp:Other><rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:subject><rdf:Bag><rdf:li>Fremd</rdf:li></rdf:Bag></dc:subject></rdf:Description></xmp:Other></rdf:Description>",
        );
        assert_eq!(read(&nested, &[]), KeywordSet::default());
        let (updated, _) = applied(&nested, &add(&["Wald"]), &[]);
        assert!(updated.contains("<rdf:li>Fremd</rdf:li>"), "left alone");
    }

    #[test]
    fn acdsees_tree_is_read_and_written_in_its_own_order() {
        let text = "<Categories><Category Assigned=\"1\">Bauwerk<Category Assigned=\"1\">Scheune</Category><Category Assigned=\"0\">Halle<Category Assigned=\"1\">Markthalle</Category></Category></Category></Categories>";
        let tree = Categories::parse(text).unwrap();
        assert_eq!(tree.assigned(), [path("Bauwerk"), path("Bauwerk/Scheune"), path("Bauwerk/Halle/Markthalle")]);
        assert_eq!(tree.text(), text);
        let kept = tree.with(&set(&["Bauwerk", "Bauwerk/Halle/Markthalle", "Wald"])).unwrap();
        assert_eq!(
            kept.text(),
            "<Categories><Category Assigned=\"1\">Bauwerk<Category Assigned=\"0\">Halle<Category Assigned=\"1\">Markthalle</Category></Category></Category><Category Assigned=\"1\">Wald</Category></Categories>"
        );
        assert_eq!(tree.with(&KeywordSet::default()), None);
        assert!(Categories::parse("<Other/>").is_err());
        assert!(Categories::parse("<Categories><Category>open").is_err());
    }

    #[test]
    fn entries_keep_their_place_when_lists_are_merged() {
        let list = |items: &[&str]| -> Vec<String> { items.iter().map(|i| (*i).to_owned()).collect() };
        assert_eq!(merged(&list(&["b", "a", "c"]), &list(&["a", "d", "b"])), list(&["b", "a", "d"]));
        assert_eq!(merged(&[], &list(&["a", "a"])), list(&["a"]));
        assert_eq!(merged(&list(&["a"]), &[]), list(&[]));
    }
}
