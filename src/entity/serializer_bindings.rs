use std::sync::Arc;

use super::properties::{ClassProperties, PropertyFilter};
use super::{ClassInfo, Serializer, SerializerContainer};

#[derive(Clone)]
struct Binding {
    name: Arc<str>,
    serializer: Arc<Serializer>,
    selection: Option<Arc<ClassProperties>>,
}

/// Per-container bindings for one immutable class/serializer schema pair.
/// Owns at most one schema pair, without raw pointers or a global cache.
#[derive(Clone, Default)]
pub(super) struct SerializerBindings {
    classes: Option<Arc<()>>,
    serializers: Option<Arc<()>>,
    entries: Vec<Option<Binding>>,
}

impl SerializerBindings {
    pub(super) fn refresh(
        &mut self,
        classes: &ClassInfo,
        serializers: &SerializerContainer,
    ) -> bool {
        if self
            .classes
            .as_ref()
            .is_some_and(|id| Arc::ptr_eq(id, classes.schema_id()))
            && self
                .serializers
                .as_ref()
                .is_some_and(|id| Arc::ptr_eq(id, serializers.schema_id()))
        {
            return false;
        }
        // IDs and their maximum were already validated when ClassInfo was built.
        let slots = classes
            .classes()
            .iter()
            .map(|class| class.class_id as usize + 1)
            .max()
            .unwrap_or(0);
        self.entries.clear();
        self.entries.resize_with(slots, || None);
        for class in classes.classes() {
            self.entries[class.class_id as usize] =
                serializers
                    .shared(&class.network_name)
                    .map(|serializer| Binding {
                        name: Arc::clone(&class.network_name),
                        serializer,
                        selection: None,
                    });
        }
        self.classes = Some(Arc::clone(classes.schema_id()));
        self.serializers = Some(Arc::clone(serializers.schema_id()));
        true
    }

    // Resolve the immutable projection once per class, alongside its serializer.
    pub(super) fn select(&mut self, filter: &PropertyFilter) {
        for entry in self.entries.iter_mut().flatten() {
            entry.selection = filter.shared(&entry.name).cloned();
        }
    }

    pub(super) fn get<'a>(
        &'a self,
        class_id: i32,
        name: &Arc<str>,
        serializers: &'a SerializerContainer,
    ) -> Option<&'a Serializer> {
        self.resolve(class_id, name, serializers, None)
            .map(|(s, _)| s)
    }

    #[inline]
    pub(super) fn resolve<'a>(
        &'a self,
        class_id: i32,
        name: &Arc<str>,
        serializers: &'a SerializerContainer,
        filter: Option<&'a PropertyFilter>,
    ) -> Option<(&'a Serializer, Option<&'a ClassProperties>)> {
        let binding = usize::try_from(class_id)
            .ok()
            .and_then(|id| self.entries.get(id))
            .and_then(Option::as_ref);
        if let Some(binding) = binding
            && (Arc::ptr_eq(&binding.name, name) || binding.name == *name)
        {
            return Some((&binding.serializer, binding.selection.as_deref()));
        }
        // Manually inserted entities can have names or IDs outside ClassInfo.
        // Preserve the public API's name-based lookup and delayed missing-name error.
        Some((serializers.get(name)?, filter.and_then(|p| p.get(name))))
    }
}

#[cfg(test)]
mod tests;
