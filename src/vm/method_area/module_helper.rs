use crate::vm::commons::tables::{DashMap, HashSet};
use crate::vm::error::{Error, Result};
use getset::Getters;
use parking_lot::Mutex;

/// The module the classes of the JDK's base are of.
pub(crate) const BASE_MODULE: &str = "java.base";

#[derive(Debug, Getters)]
pub struct Modules {
    #[getset(get = "pub")]
    registry: DashMap<String, i32>,
    #[getset(get = "pub")]
    base_classes_to_patch: Mutex<Option<HashSet<i32>>>,
    /// The version each module was defined with, by the reference to its `Module`: a module
    /// that was defined with none is not here.
    versions: DashMap<i32, String>,
}

impl Modules {
    pub fn new() -> Self {
        Self {
            registry: DashMap::default(),
            base_classes_to_patch: Mutex::new(Some(HashSet::default())),
            versions: DashMap::default(),
        }
    }

    /// Takes note of the version that the module `module_ref` refers to is defined with.
    pub(crate) fn note_version(&self, module_ref: i32, version: String) {
        self.versions.insert(module_ref, version);
    }

    /// The version that the module `module_ref` refers to was defined with, if it has one.
    pub(crate) fn version_of(&self, module_ref: i32) -> Option<String> {
        self.versions
            .get(&module_ref)
            .map(|version| version.clone())
    }

    /// Takes note of `class_ref`, the `java.lang.Class` of a class of `java.base` that was made
    /// when that module was not defined yet, to be given the module when it is.
    ///
    /// Returns the module instead if it was defined in the meantime, for the caller to give it
    /// to the class. Whoever made the class found no module a moment ago, and the thread that
    /// defines the module may have put it in the registry and taken the list of the classes
    /// that wait since: a class that came to the list after that would wait for good.
    pub(crate) fn wait_for_base_module(&self, class_ref: i32) -> Result<Option<i32>> {
        let mut waiting = self.base_classes_to_patch.lock();
        match waiting.as_mut() {
            Some(waiting) => {
                waiting.insert(class_ref);
                Ok(None)
            }
            // the list is taken after the module is put in the registry, so it is there
            None => self
                .registry
                .get(BASE_MODULE)
                .map(|module| Some(*module.value()))
                .ok_or_else(|| {
                    Error::new_execution(
                        "The classes of java.base were given their module, and it is not defined",
                    )
                }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_take_note_of_a_class_made_before_its_module_is_defined() {
        let modules = Modules::new();

        assert_eq!(modules.wait_for_base_module(5).unwrap(), None);
        assert_eq!(modules.wait_for_base_module(9).unwrap(), None);
        let waiting = modules.base_classes_to_patch().lock().clone().unwrap();
        assert_eq!(waiting, HashSet::from_iter([5, 9]));
    }

    #[test]
    fn should_tell_the_module_to_a_class_that_comes_after_those_that_waited_got_it() {
        let modules = Modules::new();
        assert_eq!(modules.wait_for_base_module(5).unwrap(), None);

        // what defining the module does: it is put in the registry, and then the list is taken
        modules.registry().insert(BASE_MODULE.to_string(), 77);
        let waited = modules.base_classes_to_patch().lock().take().unwrap();
        assert_eq!(waited, HashSet::from_iter([5]));

        // a class that found no module before that, and comes to wait after it
        assert_eq!(modules.wait_for_base_module(9).unwrap(), Some(77));
        assert!(modules.base_classes_to_patch().lock().is_none());
    }

    #[test]
    fn should_keep_the_version_a_module_was_defined_with() {
        let modules = Modules::new();
        modules.note_version(77, "26.0.2".to_string());
        modules.note_version(78, "1.0-beta".to_string());

        assert_eq!(modules.version_of(77).as_deref(), Some("26.0.2"));
        assert_eq!(modules.version_of(78).as_deref(), Some("1.0-beta"));
        // a module that was defined with no version, and no module at all
        assert_eq!(modules.version_of(79), None);
        assert_eq!(modules.version_of(0), None);
    }

    #[test]
    fn should_refuse_a_list_that_was_taken_with_no_module_defined() {
        let modules = Modules::new();
        modules.base_classes_to_patch().lock().take();

        let error = modules.wait_for_base_module(9).unwrap_err();
        assert!(error.to_string().contains("it is not defined"), "{error}");
    }
}
