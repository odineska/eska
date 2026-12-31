//! Drawings have local IDs and picture indices. Compare native semantic fields
//! without embedding image bytes in the comparison result.
use super::super::{
    Layout,
    drawings::{Drawing, PictureIdentity},
};
use super::{ObjectError, ScopeAliases, SpreadsheetChangeKind, invalid_reference, style};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct SpreadsheetDrawingChange {
    pub before_id: Option<u32>,
    pub after_id: Option<u32>,
    pub kind: SpreadsheetChangeKind,
    pub content_changed: bool,
    pub geometry_changed: bool,
    pub format_changed: bool,
    pub order_changed: bool,
    pub resource_changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Resource {
    None,
    Known(PictureIdentity),
    Unknown,
}
#[derive(PartialEq, Eq, Hash)]
struct Geometry<'a> {
    position: [u32; 4],
    offsets: [i32; 4],
    scope: Option<&'a str>,
}
#[derive(PartialEq, Eq, Hash)]
struct Content<'a> {
    kind: &'a str,
    names: Vec<&'a str>,
    parameter: Option<&'a str>,
    detail_parameter: Option<&'a str>,
    value: Option<&'a str>,
    value_kind: Option<&'a str>,
    texts: &'a BTreeMap<String, String>,
}
#[derive(PartialEq, Eq, Hash)]
struct Appearance<'a> {
    format: Option<u32>,
    picture_size: Option<&'a str>,
    auto_size: Option<bool>,
}
#[derive(PartialEq, Eq, Hash)]
struct Semantic<'a> {
    geometry: Geometry<'a>,
    content: Content<'a>,
    appearance: Appearance<'a>,
    order: u32,
    resource: Resource,
}
struct Record<'a> {
    id: u32,
    semantic: Semantic<'a>,
}
struct Side<'a> {
    pictures: BTreeMap<u32, Option<PictureIdentity>>,
    drawings: Vec<Record<'a>>,
    drawings_complete: bool,
    pictures_complete: bool,
}
pub(super) struct ResultSet {
    pub changes: Vec<SpreadsheetDrawingChange>,
    pub remapped: usize,
    pub drawings_complete: bool,
    pub picture_resources_complete: bool,
    pub picture_resources_changed: bool,
}

fn semantic<'a>(
    drawing: &'a Drawing,
    formats: &[u32],
    pictures: &BTreeMap<u32, Option<PictureIdentity>>,
    aliases: Option<&ScopeAliases<'a>>,
) -> Result<Semantic<'a>, ObjectError> {
    let mut names: Vec<_> = drawing.names.iter().map(String::as_str).collect();
    names.sort_unstable();
    let scope = drawing.columns_id.as_deref();
    Ok(Semantic {
        geometry: Geometry {
            position: [
                drawing.begin_row,
                drawing.begin_column,
                drawing.end_row,
                drawing.end_column,
            ],
            offsets: [
                drawing.begin_row_offset,
                drawing.begin_column_offset,
                drawing.end_row_offset,
                drawing.end_column_offset,
            ],
            scope: scope.map(|id| aliases.map_or(id, |a| a.resolve(id))),
        },
        content: Content {
            kind: &drawing.kind,
            names,
            parameter: drawing.parameter.as_deref(),
            detail_parameter: drawing.detail_parameter.as_deref(),
            value: drawing.value.as_deref(),
            value_kind: drawing.value_kind,
            texts: &drawing.texts,
        },
        appearance: Appearance {
            format: style(formats, drawing.format)?,
            picture_size: drawing.picture_size.as_deref(),
            auto_size: drawing.auto_size,
        },
        order: drawing.z_order,
        resource: drawing.picture_index.map_or(Resource::None, |id| {
            pictures
                .get(&id)
                .copied()
                .flatten()
                .map_or(Resource::Unknown, Resource::Known)
        }),
    })
}
fn side<'a>(
    layout: Option<&'a Layout>,
    formats: &[u32],
    aliases: Option<&ScopeAliases<'a>>,
) -> Result<Side<'a>, ObjectError> {
    let mut pictures = BTreeMap::new();
    let mut drawings = Vec::new();
    let mut drawings_complete = true;
    let mut pictures_complete = true;
    if let Some(layout) = layout {
        for picture in &layout.pictures {
            if pictures.insert(picture.index, picture.identity).is_some() {
                return Err(invalid_reference());
            }
        }
        pictures_complete =
            pictures.len() == layout.picture_count && pictures.values().all(Option::is_some);
        let (mut ids, mut order, mut names) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        let scopes = layout
            .drawings
            .iter()
            .any(|drawing| drawing.columns_id.is_some())
            .then(|| {
                layout
                    .column_sets
                    .iter()
                    .filter_map(|set| set.id.as_deref())
                    .collect::<BTreeSet<_>>()
            });
        for drawing in &layout.drawings {
            if !ids.insert(drawing.id) {
                return Err(invalid_reference());
            }
            if !order.insert(drawing.z_order)
                || drawing
                    .names
                    .iter()
                    .any(|name| !names.insert(name.as_str()))
            {
                drawings_complete = false;
            }
            if !matches!(drawing.kind.as_str(), "Picture" | "Text" | "Line")
                || drawing
                    .columns_id
                    .as_deref()
                    .is_some_and(|id| !scopes.as_ref().is_some_and(|scopes| scopes.contains(id)))
            {
                drawings_complete = false;
            }
            let semantic = semantic(drawing, formats, &pictures, aliases)?;
            if semantic.resource == Resource::Unknown {
                pictures_complete = false;
            }
            drawings.push(Record {
                id: drawing.id,
                semantic,
            });
        }
        drawings_complete &=
            drawings.len() == layout.drawing_count && layout.unresolved_drawing_names.is_empty();
    }
    Ok(Side {
        pictures,
        drawings,
        drawings_complete,
        pictures_complete,
    })
}

/// Exact semantic matches precede names and stable IDs. Generated IDs can overlap
/// in independently authored layouts, so ID alone must not take precedence.
fn match_unique<'records, 'layout, K: Eq + std::hash::Hash>(
    left: &'records [Record<'layout>],
    right: &'records [Record<'layout>],
    pairs: &mut [Option<usize>],
    used: &mut [bool],
    mut key: impl FnMut(&'records Record<'layout>) -> Option<K>,
) {
    fn insert<K: Eq + std::hash::Hash>(map: &mut HashMap<K, Option<usize>>, key: K, index: usize) {
        map.entry(key)
            .and_modify(|v| *v = None)
            .or_insert(Some(index));
    }
    let (mut l, mut r) = (HashMap::new(), HashMap::new());
    for (i, item) in left.iter().enumerate() {
        if pairs[i].is_none()
            && let Some(key) = key(item)
        {
            insert(&mut l, key, i);
        }
    }
    for (i, item) in right.iter().enumerate() {
        if !used[i]
            && let Some(key) = key(item)
        {
            insert(&mut r, key, i);
        }
    }
    for (key, index) in l {
        if let (Some(i), Some(Some(j))) = (index, r.get(&key)) {
            pairs[i] = Some(*j);
            used[*j] = true;
        }
    }
}
fn change(a: Option<&Record<'_>>, b: Option<&Record<'_>>) -> Option<SpreadsheetDrawingChange> {
    let (content_changed, geometry_changed, format_changed, order_changed, resource_changed) =
        match (a, b) {
            (Some(a), Some(b)) => (
                a.semantic.content != b.semantic.content,
                a.semantic.geometry != b.semantic.geometry,
                a.semantic.appearance != b.semantic.appearance,
                a.semantic.order != b.semantic.order,
                a.semantic.resource != b.semantic.resource
                    && (a.semantic.resource != Resource::Unknown
                        && b.semantic.resource != Resource::Unknown
                        || a.semantic.resource == Resource::None
                        || b.semantic.resource == Resource::None),
            ),
            (Some(d), None) | (None, Some(d)) => (
                true,
                true,
                true,
                true,
                d.semantic.resource != Resource::None,
            ),
            (None, None) => return None,
        };
    if !(content_changed || geometry_changed || format_changed || order_changed || resource_changed)
    {
        return None;
    }
    Some(SpreadsheetDrawingChange {
        before_id: a.map(|d| d.id),
        after_id: b.map(|d| d.id),
        kind: if a.is_none() {
            SpreadsheetChangeKind::Added
        } else if b.is_none() {
            SpreadsheetChangeKind::Removed
        } else {
            SpreadsheetChangeKind::Changed
        },
        content_changed,
        geometry_changed,
        format_changed,
        order_changed,
        resource_changed,
    })
}
pub(super) fn compare<'a>(
    left: Option<&'a Layout>,
    right: Option<&'a Layout>,
    formats: [&[u32]; 2],
    aliases: &ScopeAliases<'a>,
) -> Result<ResultSet, ObjectError> {
    let a = side(left, formats[0], None)?;
    let b = side(right, formats[1], Some(aliases))?;
    let (mut pairs, mut used) = (vec![None; a.drawings.len()], vec![false; b.drawings.len()]);
    // Borrow the typed records as keys. Avoid serializing/cloning text, geometry
    // or picture digests just to match local identifiers.
    match_unique(&a.drawings, &b.drawings, &mut pairs, &mut used, |r| {
        Some(&r.semantic)
    });
    match_unique(&a.drawings, &b.drawings, &mut pairs, &mut used, |r| {
        (!r.semantic.content.names.is_empty()).then_some(r.semantic.content.names.as_slice())
    });
    match_unique(&a.drawings, &b.drawings, &mut pairs, &mut used, |r| {
        Some(r.id)
    });
    let mut changes = Vec::new();
    let mut remapped = 0;
    for (i, record) in a.drawings.iter().enumerate() {
        let other = pairs[i].map(|j| &b.drawings[j]);
        remapped += usize::from(other.is_some_and(|v| v.id != record.id));
        changes.extend(change(Some(record), other));
    }
    for (i, record) in b.drawings.iter().enumerate() {
        if !used[i] {
            changes.extend(change(None, Some(record)));
        }
    }
    changes.sort_unstable_by_key(|c| (c.before_id, c.after_id));
    let mut a_resources: Vec<_> = a.pictures.values().copied().collect();
    let mut b_resources: Vec<_> = b.pictures.values().copied().collect();
    a_resources.sort_unstable();
    b_resources.sort_unstable();
    Ok(ResultSet {
        changes,
        remapped,
        drawings_complete: a.drawings_complete && b.drawings_complete,
        picture_resources_complete: a.pictures_complete && b.pictures_complete,
        picture_resources_changed: a_resources != b_resources,
    })
}
