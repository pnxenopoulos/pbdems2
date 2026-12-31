use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::entities::resolve_field_path;
use super::field_path::FieldPath;
use super::{
    Entity, EntityChange, EntityChangeKind, EntityId, Serializer, SerializerContainer,
    SerializerField,
};
use crate::{Error, Result};

/// Immutable, schema-bound selection of properties to materialize.
///
/// Listed classes retain only selected properties and their descendants.
/// Unlisted classes retain all properties; combine this with a class filter to
/// omit other classes. Missing classes or paths select nothing, allowing optional
/// fields across game builds. The default selection retains pointer presence
/// and dynamic-array lengths. [`Self::for_query`] retains only shapes needed
/// to invalidate selected descendants.
///
/// Compile from the playback's serializers. A different serializer schema is
/// rejected rather than interpreting packed keys against another layout.
/// Unselected values use the decoder's skip path unless an explicit wire
/// frame allows a filtered session to skip the remaining payload directly.
/// Use `Entity::field_value` or `Entity::try_get` to distinguish omitted values
/// from zero. Create a new session to change or widen the selection.
#[derive(Clone, Debug)]
pub struct PropertyFilter(Arc<Selection>);

#[derive(Debug)]
struct Selection {
    schema: Arc<()>,
    classes: FxHashMap<String, Arc<ClassProperties>>,
}

#[derive(Debug, Default)]
pub(super) struct ClassProperties {
    // Identifies the exact schema, class and projection across filter clones.
    pub(super) identity: Arc<()>,
    serializer: Option<Arc<Serializer>>,
    keys: FxHashSet<u64>,
    subtrees: Vec<Prefix>,
    // Query projections can skip framed tails beyond the last selected root.
    query_roots: Option<Vec<bool>>,
    watched: Option<Box<FieldGroups>>,
}

/// One update to watched fields. Masks describe writes, including equal
/// values, and possible invalidations from changes to a parent or lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldChange {
    /// Entity identity including the slot serial.
    pub id: EntityId,
    /// Reason for the notification.
    pub kind: EntityChangeKind,
    /// Union of matching bits assigned by [PropertyFilter::for_tracked_query].
    pub groups: u64,
}

#[derive(Debug, Default)]
struct FieldGroups {
    all: u64,
    keys: FxHashMap<u64, u64>,
    subtrees: Vec<(Prefix, u64)>,
}

#[derive(Debug)]
struct Prefix {
    mask: u64,
    key: u64,
    depth: usize,
}

impl PropertyFilter {
    /// Resolve per-class dotted paths using one serializer schema.
    ///
    /// A composite or array path selects its entire subtree, including future
    /// array elements. A numeric dynamic-array element path selects only that element and its
    /// descendants. Repeated class entries are combined.
    pub fn new<C, P, S>(
        serializers: &SerializerContainer,
        classes: impl IntoIterator<Item = (C, P)>,
    ) -> Self
    where
        C: Into<String>,
        P: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let classes = classes
            .into_iter()
            .map(|(name, paths)| (name.into(), paths.into_iter().map(Into::into).collect(), 0))
            .collect();
        Self::compile(serializers, classes, false)
    }

    /// Select only the requested paths, their subtrees and the ancestor fields
    /// needed to invalidate them. Unrelated pointer and array shapes are omitted.
    pub fn for_query(serializers: &SerializerContainer, classes: Vec<(&str, Vec<String>)>) -> Self {
        Self::compile(
            serializers,
            classes
                .into_iter()
                .map(|(name, paths)| (name.to_owned(), paths, 0))
                .collect(),
            true,
        )
    }

    /// Compile a query with per-field notification masks. Entries are
    /// (class, dotted path, mask). Supply zero to retain a field silently.
    /// Overlapping paths combine their masks. Missing properties are ignored.
    ///
    /// [super::EntityContainer::field_changes] reports writes to a watched
    /// path, its ancestors or its descendants. Creation, reactivation, PVS
    /// departure and deletion report all masks registered for the class.
    pub fn for_tracked_query(
        serializers: &SerializerContainer,
        fields: &[(&str, &str, u64)],
    ) -> Self {
        Self::compile(
            serializers,
            fields
                .iter()
                .map(|&(name, path, mask)| (name.to_owned(), vec![path.to_owned()], mask))
                .collect(),
            true,
        )
    }

    // Keep schema walking out of the public generic constructor. Besides reducing
    // client code size, this leaves the shared field resolver local to the decoder.
    fn compile(
        serializers: &SerializerContainer,
        classes: Vec<(String, Vec<String>, u64)>,
        requested_only: bool,
    ) -> Self {
        let mut selections: FxHashMap<String, ClassProperties> = FxHashMap::default();
        for (name, paths, mask) in classes {
            let serializer = serializers.shared(&name);
            let selected = selections.entry(name).or_default();
            let Some(serializer) = serializer else {
                continue;
            };
            selected.serializer = Some(Arc::clone(&serializer));
            if requested_only && selected.query_roots.is_none() {
                selected.query_roots = Some(vec![false; serializer.fields.len()]);
            }
            for path in paths {
                let Some(key) = serializer.resolve_field_key(&path) else {
                    continue;
                };
                if !selected.keys.insert(key) && !requested_only {
                    continue;
                }
                let mut watch =
                    (mask != 0).then(|| selected.watched.get_or_insert_with(Default::default));
                if let Some(groups) = &mut watch {
                    groups.all |= mask;
                    *groups.keys.entry(key).or_default() |= mask;
                }
                let field_path = FieldPath::unpack(key);
                if let Some(roots) = &mut selected.query_roots {
                    roots[field_path.get(0)] = true;
                    let mut ancestor = field_path;
                    while ancestor.last > 0 {
                        ancestor.data[ancestor.last] = 0;
                        ancestor.last -= 1;
                        let parent = ancestor.pack_decoded();
                        selected.keys.insert(parent);
                        if let Some(groups) = &mut watch {
                            *groups.keys.entry(parent).or_default() |= mask;
                        }
                    }
                }
                if let Ok(field) = resolve_field_path(&serializer, &field_path)
                    && (field.field_serializer.is_some() || field.is_dynamic_array())
                {
                    selected.subtrees.push(Prefix::new(key));
                    if let Some(groups) = watch {
                        groups.subtrees.push((Prefix::new(key), mask));
                    }
                }
            }
        }
        Self(Arc::new(Selection {
            schema: Arc::clone(serializers.schema_id()),
            classes: selections
                .into_iter()
                .map(|(k, v)| (k, Arc::new(v)))
                .collect(),
        }))
    }

    pub(crate) fn validate(&self, serializers: &SerializerContainer) -> Result<()> {
        if Arc::ptr_eq(&self.0.schema, serializers.schema_id()) {
            return Ok(());
        }
        Err(Error::Parse { context: "property filter belongs to a different serializer schema; create a new filter and session".into() })
    }

    pub(super) fn get(&self, class: &str) -> Option<&ClassProperties> {
        self.shared(class).map(Arc::as_ref)
    }

    pub(super) fn shared(&self, class: &str) -> Option<&Arc<ClassProperties>> {
        self.0.classes.get(class)
    }

    pub(super) fn retain_entity(&self, entity: &mut Entity) {
        if let Some(properties) = self.get(&entity.class_name) {
            entity.fields.retain(|&key, _| {
                let path = FieldPath::unpack(key);
                path.try_pack().is_some()
                    && properties.serializer.as_ref().is_some_and(|serializer| {
                        resolve_field_path(serializer, &path)
                            .is_ok_and(|field| properties.retains(key, field))
                    })
            });
        }
    }
}

impl ClassProperties {
    // Query compilation records all ancestors of each requested field.
    // A missing parent outside a selected subtree rules out every element.
    pub(super) fn skips_children(&self, parent: &FieldPath) -> bool {
        let key = parent.pack_decoded();
        self.query_roots.is_some() && !self.keys.contains(&key) && !self.in_subtree(key)
    }

    /// The wire frame can skip the trailing values after the last possible match.
    /// Inspect the actual paths, including non-topological updates.
    pub(super) fn value_prefix(&self, paths: &[FieldPath]) -> usize {
        let Some(roots) = &self.query_roots else {
            return paths.len();
        };
        paths
            .iter()
            .rposition(|p| match roots.get(p.get(0)) {
                None => true,
                Some(false) => false,
                // Query roots include the ancestors of every selected field.
                Some(true) if p.last == 0 => true,
                Some(true) => {
                    let key = p.pack_decoded();
                    self.keys.contains(&key) || self.in_subtree(key)
                }
            })
            .map_or(0, |i| i + 1)
    }

    #[inline]
    pub(super) fn retains(&self, key: u64, field: &SerializerField) -> bool {
        if key >> 61 == 0
            && let Some(roots) = &self.query_roots
        {
            return roots.get(key as usize).copied().unwrap_or(false);
        }
        self.keys.contains(&key)
            || (self.query_roots.is_none()
                && (field.metadata.is_pointer() || field.is_dynamic_array()))
            || self.in_subtree(key)
    }

    #[inline]
    fn in_subtree(&self, key: u64) -> bool {
        self.subtrees.iter().any(|prefix| prefix.matches(key))
    }

    pub(super) fn notify(
        &self,
        change: &EntityChange,
        paths: &[FieldPath],
        out: &mut Vec<FieldChange>,
    ) {
        let Some(watched) = &self.watched else { return };
        let mut groups = watched.all;
        if change.kind == EntityChangeKind::Updated {
            groups = 0;
            for path in paths {
                let key = path.pack_decoded();
                groups |= watched.keys.get(&key).copied().unwrap_or_default();
                for (prefix, mask) in &watched.subtrees {
                    if prefix.matches(key) {
                        groups |= mask;
                    }
                }
                if groups == watched.all {
                    break;
                }
            }
        }
        if groups != 0 {
            out.push(FieldChange {
                id: change.id(),
                kind: change.kind,
                groups,
            });
        }
    }
}

impl Prefix {
    fn new(key: u64) -> Self {
        let mask = FieldPath::prefix_mask(key);
        Self {
            mask,
            key: key & mask,
            depth: (key >> 61) as usize,
        }
    }

    fn matches(&self, key: u64) -> bool {
        key & self.mask == self.key && (key >> 61) as usize >= self.depth
    }
}
