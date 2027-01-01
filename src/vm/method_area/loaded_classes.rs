use crate::vm::commons::tables::{DashMap, IndexSet};
use crate::vm::error::{Error, Result};
use crate::vm::heap::heap::HEAP;
use crate::vm::heap::java_instance::JavaInstance;
use crate::vm::helper::undecorate;
use crate::vm::method_area::by_id::ById;
use crate::vm::method_area::java_class::JavaClass;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::method_area::module_helper::BASE_MODULE;
use crate::vm::method_area::primitives_helper::{is_primitive_type, name_of_type};
use crate::vm::UNNAMED_MODULE_REF;
use derive_new::new;
use jclassmodel::modifiers::{ClassModifier, NestedClassModifier};
use jdescriptor::TypeDescriptor;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicI8, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use tracing::trace;

pub(crate) static CLASSES: LazyLock<LoadedClasses> = LazyLock::new(LoadedClasses::default);

#[derive(Debug, Default)]
pub(crate) struct LoadedClasses {
    loaded_classes: DashMap<String, Arc<ClassEntry>>,
    /// The classes at the places of their ids: an id is given out for each class in turn, and
    /// a class is asked for by its id all the time.
    by_id: ById<Arc<JavaClass>>,
    next_id: AtomicUsize,
    /// Held by the one thread that gives a class its place in the table, see [`Self::define`].
    defining: Mutex<()>,

    construct_stage: AtomicI8,
}

#[derive(Debug, new)]
struct ClassEntry {
    klass: Arc<JavaClass>,
    id: usize,
}

static UNNAMED_MODULE_OF_A_LOADER: KnownField =
    KnownField::new("java/lang/ClassLoader", "unnamedModule");

static LOADER_OF_A_MODULE: KnownField = KnownField::new("java/lang/Module", "loader");

const OBJECT: &str = "java/lang/Object";
const CLASS: &str = "java/lang/Class";
const CLASS_FILE_ACCESS_FLAGS: &str = "classFileAccessFlags";

impl LoadedClasses {
    /// Checks if class is already loaded
    pub fn is_loaded(&self, fully_qualified_class_name: &str) -> bool {
        let fully_qualified_class_name = undecorate(fully_qualified_class_name);
        self.loaded_classes.contains_key(fully_qualified_class_name)
    }

    /// Every class loaded so far. None is ever unloaded.
    pub(crate) fn all(&self) -> Vec<Arc<JavaClass>> {
        // an id is taken before its class is in the table: one that is not there yet is left
        // out
        (0..self.next_id.load(Ordering::SeqCst))
            .filter_map(|id| self.by_id.get(id).cloned())
            .collect()
    }

    /// Gets class by its internal id
    pub fn get_by_id(&self, id: usize) -> Result<Arc<JavaClass>> {
        self.by_id(id).cloned()
    }

    /// The class of the id `id`, where it is in the table: for a look at it that keeps nothing
    /// of it. It is at the place of its id, which is an index away.
    #[cfg_attr(optimized, inline(always))]
    pub(crate) fn by_id(&self, id: usize) -> Result<&Arc<JavaClass>> {
        self.by_id
            .get(id)
            .ok_or_else(|| Error::new_execution(&format!("Class with id {id} not found")))
    }

    /// Gets class by name, loading it if necessary
    pub fn get(&self, fully_qualified_class_name: &str) -> Result<Arc<JavaClass>> {
        // A class is asked for all the time, and is there every time but the first: nothing is
        // made for it then, where `get_full` makes a copy of its name.
        let loaded = self
            .loaded_classes
            .get(undecorate(fully_qualified_class_name));
        if let Some(entry) = loaded {
            return Ok(Arc::clone(&entry.value().klass));
        }
        self.get_full(fully_qualified_class_name)
            .map(|(_id, _key, klass)| klass)
    }

    /// Gets class by name, loading it if necessary
    /// todo: Multistage loading will be here including using class loaders
    pub fn get_full(
        &self,
        fully_qualified_class_name: &str,
    ) -> Result<(usize, String, Arc<JavaClass>)> {
        let fully_qualified_class_name = undecorate(fully_qualified_class_name);

        if let Some((id, key, klass)) = self.get_full_impl(fully_qualified_class_name) {
            return Ok((id, key, klass));
        }

        // Two threads that find no class of this name each make one here. The first of them to
        // get to `define` has its class put in the table, and both go on with that one.
        let klass = if fully_qualified_class_name.starts_with('[') {
            self.make_array_class(fully_qualified_class_name)
        } else {
            with_method_area(|a| a.load_class_file(fully_qualified_class_name))?
        };

        self.insert_klass(klass, None)
    }

    fn get_full_impl(
        &self,
        fully_qualified_class_name: &str,
    ) -> Option<(usize, String, Arc<JavaClass>)> {
        self.loaded_classes
            .get(fully_qualified_class_name)
            .map(|entry| {
                (
                    entry.value().id,
                    entry.key().to_string(),
                    Arc::clone(&entry.value().klass),
                )
            })
    }

    /// Inserts class into loaded classes, returns existing if already present
    /// Returns (klass_id, fully_qualified_class_name, klass)
    pub fn insert_klass(
        &self,
        klass: Arc<JavaClass>,
        class_loader_ref: Option<i32>,
    ) -> Result<(usize, String, Arc<JavaClass>)> {
        let fully_qualified_class_name = klass.this_class_name();
        if let Some((id, key, klass)) = self.get_full_impl(fully_qualified_class_name) {
            return Ok((id, key.to_string(), Arc::clone(&klass)));
        }

        if !fully_qualified_class_name.starts_with('[') {
            // this is not an array class - insert directly
            self.perform_insertion(&klass, None, class_loader_ref)
        } else {
            self.perform_array_insertion(&klass, class_loader_ref)
        }
    }

    /// The id of the next class, which no other class gets.
    fn take_id(&self) -> usize {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    /// Puts `klass` in the table, to be found by its name and by `id`.
    fn insert_full_impl(
        &self,
        fully_qualified_class_name: &str,
        id: usize,
        klass: Arc<JavaClass>,
    ) {
        // by its id first: whoever finds a class by its name may ask for it by its id next
        self.by_id.put(id, Arc::clone(&klass));
        let entry = Arc::new(ClassEntry::new(klass, id));
        self.loaded_classes
            .insert(fully_qualified_class_name.to_string(), entry);
    }

    /// Puts `klass` in the table unless a class of its name is there, and returns the class of
    /// that name that is in the table after that, with its id and its name.
    ///
    /// `complete` is called with the id that `klass` gets, before `klass` is in the table, and
    /// gives it what a class in the table has, its mirror: a thread that finds a class by its
    /// name or by its id finds it complete. One thread at a time is in here. So of the threads
    /// that load a class of one name, each with a `JavaClass` of its own, one has its class put
    /// in the table, and the others find that class here and go on with it, not with their own:
    /// a class has one `JavaClass`, one mirror and one set of static fields.
    ///
    /// `complete` runs with the lock held, so it must not come back here: it loads no class.
    fn define(
        &self,
        klass: &Arc<JavaClass>,
        complete: impl FnOnce(usize) -> Result<()>,
    ) -> Result<(usize, String, Arc<JavaClass>)> {
        let fully_qualified_class_name = klass.this_class_name();

        let _defining = self.defining.lock();
        if let Some(there) = self.get_full_impl(fully_qualified_class_name) {
            return Ok(there);
        }

        let klass_id = self.take_id();
        complete(klass_id)?;
        self.insert_full_impl(fully_qualified_class_name, klass_id, Arc::clone(klass));
        trace!("<CLASS LOADED> -> {}", fully_qualified_class_name);

        Ok((
            klass_id,
            fully_qualified_class_name.to_string(),
            Arc::clone(klass),
        ))
    }

    fn perform_insertion(
        &self,
        klass: &Arc<JavaClass>,
        component_type_ref: Option<i32>,
        class_loader_ref: Option<i32>,
    ) -> Result<(usize, String, Arc<JavaClass>)> {
        self.define(klass, |klass_id| {
            let (_class_klass_id, _name, class_klass) =
                self.get_full_impl(CLASS).ok_or_else(|| {
                    Error::new_execution(&format!("{CLASS} class not found in loaded classes"))
                })?;

            Self::create_clazz_instance(
                klass,
                klass_id,
                &class_klass,
                component_type_ref,
                class_loader_ref,
            )
        })
    }

    fn perform_array_insertion(
        &self,
        array_klass: &Arc<JavaClass>,
        class_loader_ref: Option<i32>,
    ) -> Result<(usize, String, Arc<JavaClass>)> {
        let fully_qualified_class_name = array_klass.this_class_name();
        if let Ok(TypeDescriptor::Array(value, dimension)) =
            fully_qualified_class_name.parse::<TypeDescriptor>()
        {
            // Create a component class first
            let component_name = value.to_string();
            let component_name = name_of_type(&component_name);
            let component_klass =
                if let Some((_id, _name, klass)) = self.get_full_impl(component_name) {
                    Ok(Arc::clone(&klass))
                } else {
                    with_method_area(|a| a.load_class_file(component_name))
                }?;

            let (_, _, component_klass) =
                self.perform_insertion(&component_klass, None, class_loader_ref)?;

            // Create array classes from component up to the full array class (except the last one which is created outside)
            let mut component_type_ref = component_klass.mirror_clazz_ref()?;
            // an array has the loader of its elements, whoever asked for it (JVMS §5.3.3)
            let class_loader_ref =
                Some(HEAP.get_object_field_value(component_type_ref, CLASS, "classLoader")?[0]);
            for padding in (1..dimension as usize).rev() {
                let name = &fully_qualified_class_name[padding..];
                let (_klass_id, _name, klass) =
                    if let Some((id, key, klass)) = self.get_full_impl(name) {
                        // if sub-array class is already created, we just reuse it
                        Ok((id, key.to_string(), Arc::clone(&klass)))
                    } else {
                        // create sub-array class
                        let sub_array_klass = self.make_array_class(name);

                        self.perform_insertion(
                            &sub_array_klass,
                            Some(component_type_ref),
                            class_loader_ref,
                        )
                    }?;

                component_type_ref = klass.mirror_clazz_ref()?;
            }

            // Finally, create the full array class
            self.perform_insertion(array_klass, Some(component_type_ref), class_loader_ref)
        } else {
            Err(Error::new_execution(&format!(
                "Unexpected descriptor {fully_qualified_class_name}"
            )))
        }
    }

    /// What `Class.getModifiers()` gives for a class of arrays whose components have the
    /// modifiers `component`: an array can be named where its components can, and has no subclass
    /// and no constructor.
    fn modifiers_of_array(component: i32) -> i32 {
        let access = NestedClassModifier::Public
            | NestedClassModifier::Private
            | NestedClassModifier::Protected;
        let always = ClassModifier::Final | ClassModifier::Abstract;

        component & i32::from(access.bits()) | i32::from(always.bits())
    }

    fn create_clazz_instance(
        klass: &Arc<JavaClass>,
        klass_id: usize,
        class_klass: &Arc<JavaClass>,
        component_type_ref: Option<i32>,
        class_loader_ref: Option<i32>,
    ) -> Result<()> {
        let class_instance = JavaInstance::new_mirror(class_klass.layout()?, klass_id);
        class_instance.set_field_value(
            CLASS,
            "componentType",
            vec![component_type_ref.unwrap_or(0)],
        )?;

        class_instance.set_field_value(
            CLASS,
            "primitive",
            vec![if is_primitive_type(klass.this_class_name()) {
                1
            } else {
                0
            }],
        )?;
        let class_modifiers = match component_type_ref {
            Some(component_ref) => {
                let component = HEAP.get_object_field_value(component_ref, CLASS, "modifiers")?[0];
                Self::modifiers_of_array(component)
            }
            None => klass.reflection_modifiers() as i32,
        };
        class_instance.set_field_value(CLASS, "modifiers", vec![class_modifiers])?;
        // JDK 26+ keeps the raw class file access flags in the mirror instead of fetching them
        // through the `Reflection.getClassAccessFlags` native.
        if class_klass
            .instance_field_descriptor(CLASS_FILE_ACCESS_FLAGS)
            .is_some()
        {
            class_instance.set_field_value(
                CLASS,
                CLASS_FILE_ACCESS_FLAGS,
                vec![klass.class_modifiers().bits() as i32],
            )?;
        }

        let (module_ref, in_the_jdk, patch) = with_method_area(|a| {
            let file_name = format!("{}.class", Self::module_owner(klass.this_class_name()));
            if let Some(package) = a.modules_mapping().get(&file_name) {
                let modules = a.modules();
                let registry = modules.registry();
                let module_ref = registry.get(package).map(|got| *got.value()).unwrap_or(0);
                let patch = package == BASE_MODULE && module_ref == 0;
                Ok::<_, Error>((module_ref, true, patch))
            } else {
                // Set unnamed module
                let module_ref = match class_loader_ref {
                    None | Some(0) => UNNAMED_MODULE_REF.get().copied().unwrap_or(0),
                    Some(loader_ref) => UNNAMED_MODULE_OF_A_LOADER.reference(loader_ref)?,
                };
                Ok::<_, Error>((module_ref, false, false))
            }
        })?;
        class_instance.set_field_value(CLASS, "module", vec![module_ref])?;

        // A class that the VM found itself is of the loader that its module is of. The classes of
        // one module have one loader that way, whether the VM found them or that loader.
        let class_loader_ref = match class_loader_ref {
            None | Some(0) if in_the_jdk && module_ref != 0 => {
                LOADER_OF_A_MODULE.reference(module_ref)?
            }
            class_loader_ref => class_loader_ref.unwrap_or(0),
        };
        class_instance.set_field_value(CLASS, "classLoader", vec![class_loader_ref])?;

        let class_instance_id = HEAP.create_instance(class_instance);

        if patch {
            // The class waits for its module to be defined. If another thread defined it since
            // this one found none, the classes that waited have their module already, and this
            // one gets it here.
            let defined_meanwhile = with_method_area(|method_area| {
                method_area
                    .modules()
                    .wait_for_base_module(class_instance_id)
            })?;
            if let Some(module_ref) = defined_meanwhile {
                HEAP.set_object_field_value(class_instance_id, CLASS, "module", vec![module_ref])?;
            }
        }

        klass.inject_mirror_clazz_ref(class_instance_id)
    }

    /// Returns the class whose module the given class belongs to: arrays belong to the module of
    /// their innermost element class, primitives (and primitive arrays) belong to `java.base`.
    fn module_owner(class_name: &str) -> &str {
        let element_name = match class_name.trim_start_matches('[') {
            element if element.len() < class_name.len() => name_of_type(element),
            _ => class_name,
        };

        if is_primitive_type(element_name) {
            OBJECT
        } else {
            element_name
        }
    }

    /// Pre-construction initialization
    /// Used to load Object and Class classes before any other class loading
    pub fn pre_construct(&self) -> Result<()> {
        let current_stage = self.construct_stage.fetch_add(1i8, Ordering::SeqCst);
        if current_stage == 0 {
            // These two are in the table before they have their mirrors, which `post_construct`
            // makes: the mirror of a class is an instance of the second, and that one is a
            // subclass of the first. No other thread runs yet.
            let object_klass = with_method_area(|a| a.load_class_file(OBJECT))?;
            self.insert_full_impl(OBJECT, self.take_id(), Arc::clone(&object_klass));
            trace!("<CLASS LOADED> -> {OBJECT}");

            let class_klass = with_method_area(|a| a.load_class_file(CLASS))?;
            self.insert_full_impl(CLASS, self.take_id(), Arc::clone(&class_klass));
            trace!("<CLASS LOADED> -> {CLASS}");

            Ok(())
        } else {
            Err(Error::new_execution(&format!(
                "pre_construct: wrong construction stage: {current_stage}"
            )))
        }
    }

    /// Post-construction initialization
    /// Used to create Class<Class> and Class<Object> instances to avoid infinite recursion during class loading
    pub fn post_construct(&self) -> Result<()> {
        let current_stage = self.construct_stage.fetch_add(1i8, Ordering::SeqCst);
        if current_stage == 1 {
            // Create Class<Class> instance
            let (class_klass_id, _name, class_klass) =
                self.get_full_impl(CLASS).ok_or_else(|| {
                    Error::new_execution(&format!("{CLASS} class not found in loaded classes"))
                })?;
            Self::create_clazz_instance(&class_klass, class_klass_id, &class_klass, None, None)?;

            // Create Class<Object> instance
            let (object_klass_id, _name, object_klass) =
                self.get_full_impl(OBJECT).ok_or_else(|| {
                    Error::new_execution(&format!("{OBJECT} class not found in loaded classes"))
                })?;
            Self::create_clazz_instance(&object_klass, object_klass_id, &class_klass, None, None)?;

            Ok(())
        } else {
            Err(Error::new_execution(&format!(
                "post_construct: wrong construction stage: {current_stage}"
            )))
        }
    }

    /// Makes the class of arrays of the internal name `name`.
    fn make_array_class(&self, name: &str) -> Arc<JavaClass> {
        let element = name_of_type(name.trim_start_matches('['));
        // The last slash in the name of a hidden class, `pkg.Main/0x…`, stays one. No name
        // loads such a class, so it is in the table before there is an array of it.
        let external_name = match self.get_full_impl(element) {
            Some((_, _, klass)) if klass.is_hidden() => {
                name.replace(element, klass.external_name())
            }
            _ => name.replace('/', "."),
        };
        Self::generate_synthetic_array_class(name, external_name)
    }

    fn generate_synthetic_array_class(
        array_class_name_internal: &str,
        array_class_name_external: String,
    ) -> Arc<JavaClass> {
        Arc::new(JavaClass::synthetic(
            array_class_name_internal.to_string(),
            array_class_name_external,
            Some(OBJECT.to_string()),
            IndexSet::from_iter([
                "java/lang/Cloneable".to_string(),
                "java/io/Serializable".to_string(),
            ]),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::sync::Barrier;

    /// A class of the name `name` that no other is the same `JavaClass` as.
    fn class_of_its_own(name: &str) -> Arc<JavaClass> {
        LoadedClasses::generate_synthetic_array_class(name, name.replace('/', "."))
    }

    #[test]
    fn should_give_a_class_of_arrays_the_access_of_its_components() {
        // public, private, protected and none, each with flags that an array has not: static,
        // interface and enum
        for (component, array) in [
            (0x0001, 0x0411),
            (0x000a, 0x0412),
            (0x060c, 0x0414),
            (0x4010, 0x0410),
        ] {
            let modifiers = LoadedClasses::modifiers_of_array(component);
            assert_eq!(modifiers, array, "{component:#x}");
            // the components of a class of arrays of arrays
            assert_eq!(LoadedClasses::modifiers_of_array(modifiers), array);
        }
    }

    #[test]
    fn should_put_a_class_in_the_table_only_when_it_is_complete() {
        let table = LoadedClasses::default();
        let klass = class_of_its_own("[Lsamples/Waiting;");
        let (is_inside, inside) = mpsc::channel();
        let (go_on, may_go_on) = mpsc::channel();

        std::thread::scope(|scope| {
            let (table, klass) = (&table, &klass);
            let defining = scope.spawn(move || {
                table.define(klass, |klass_id| {
                    is_inside.send(klass_id).unwrap();
                    may_go_on.recv().unwrap();
                    klass.inject_mirror_clazz_ref(41)
                })
            });

            // the class is being made complete: what is found of it is looked at after the
            // thread was let go on, for it not to wait for good if something is
            let klass_id = inside.recv().unwrap();
            let found_meanwhile = (
                table.is_loaded("[Lsamples/Waiting;"),
                table.get_full_impl("[Lsamples/Waiting;").is_some(),
                table.get_by_id(klass_id).is_ok(),
                table.all().len(),
            );
            go_on.send(()).unwrap();
            let (defined_id, name, defined) = defining.join().unwrap().unwrap();
            assert_eq!(found_meanwhile, (false, false, false, 0));
            assert_eq!(
                (defined_id, name.as_str()),
                (klass_id, "[Lsamples/Waiting;")
            );
            assert!(Arc::ptr_eq(&defined, klass));
        });

        let (found_id, _name, found) = table.get_full_impl("[Lsamples/Waiting;").unwrap();
        assert!(Arc::ptr_eq(&found, &klass));
        assert_eq!(found.mirror_clazz_ref().unwrap(), 41);
        assert!(Arc::ptr_eq(&table.get_by_id(found_id).unwrap(), &klass));
    }

    #[test]
    fn should_find_a_class_by_its_id_where_it_is_in_the_table() {
        let table = LoadedClasses::default();
        // more classes than the first bucket of the table has places
        let classes: Vec<_> = (0..1500)
            .map(|number| class_of_its_own(&format!("[Lsamples/Numbered{number};")))
            .collect();
        for (number, klass) in classes.iter().enumerate() {
            let (klass_id, _, _) = table
                .define(klass, |_| klass.inject_mirror_clazz_ref(number as i32 + 1))
                .unwrap();
            // the ids are given out in turn
            assert_eq!(klass_id, number);
        }

        for (klass_id, klass) in classes.iter().enumerate() {
            // looked at where it is: the same class each time, and the one that was put in
            let there = table.by_id(klass_id).unwrap();
            assert!(Arc::ptr_eq(there, klass), "class {klass_id}");
            assert!(std::ptr::eq(there, table.by_id(klass_id).unwrap()));
            assert!(Arc::ptr_eq(&table.get_by_id(klass_id).unwrap(), klass));
        }
        // no class has the next id yet, nor one far from it
        assert!(table.by_id(1500).is_err());
        assert!(table.get_by_id(1500).is_err());
        assert!(table.by_id(usize::MAX).is_err());

        // every class, in the order of the ids
        let all = table.all();
        assert_eq!(all.len(), 1500);
        assert!(all
            .iter()
            .zip(&classes)
            .all(|(found, klass)| Arc::ptr_eq(found, klass)));
    }

    #[test]
    fn should_give_every_thread_the_one_class_that_is_in_the_table() {
        const THREADS: usize = 8;
        const NAMES: usize = 200;
        let table = LoadedClasses::default();
        let names: Vec<String> = (0..NAMES)
            .map(|number| format!("[Lsamples/Raced{number};"))
            .collect();
        let completed: Vec<AtomicUsize> = (0..NAMES).map(|_| AtomicUsize::new(0)).collect();
        let start = Barrier::new(THREADS);
        let done = AtomicBool::new(false);

        let defined: Vec<Vec<(usize, Arc<JavaClass>)>> = std::thread::scope(|scope| {
            // whatever is found while the classes are made has its mirror
            let reader = scope.spawn(|| {
                let mut found = 0;
                while !done.load(Ordering::Relaxed) {
                    for name in &names {
                        if let Some((klass_id, _name, klass)) = table.get_full_impl(name) {
                            assert_eq!(klass.mirror_clazz_ref().unwrap(), klass_id as i32);
                            found += 1;
                        }
                    }
                }
                found
            });

            let threads: Vec<_> = (0..THREADS)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        names
                            .iter()
                            .zip(&completed)
                            .map(|(name, completed)| {
                                // each thread comes with a class of its own, as each loads one
                                let klass = class_of_its_own(name);
                                let (klass_id, _name, defined) = table
                                    .define(&klass, |klass_id| {
                                        completed.fetch_add(1, Ordering::Relaxed);
                                        klass.inject_mirror_clazz_ref(klass_id as i32)
                                    })
                                    .unwrap();
                                (klass_id, defined)
                            })
                            .collect()
                    })
                })
                .collect();
            let defined = threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect();
            done.store(true, Ordering::Relaxed);
            reader.join().unwrap();
            defined
        });

        for (number, name) in names.iter().enumerate() {
            assert_eq!(completed[number].load(Ordering::Relaxed), 1, "{name}");
            let (klass_id, _name, klass) = table.get_full_impl(name).unwrap();
            assert!(Arc::ptr_eq(&table.get_by_id(klass_id).unwrap(), &klass));
            for of_a_thread in &defined {
                let (defined_id, defined) = &of_a_thread[number];
                assert_eq!(*defined_id, klass_id, "{name}");
                assert!(Arc::ptr_eq(defined, &klass), "{name}");
            }
        }
        assert_eq!(table.all().len(), NAMES);
    }

    #[test]
    fn should_not_keep_a_class_that_was_not_made_complete() {
        let table = LoadedClasses::default();
        let klass = class_of_its_own("[Lsamples/Failing;");

        let error = table
            .define(&klass, |_klass_id| Err(Error::new_execution("no mirror")))
            .unwrap_err();
        assert!(error.to_string().contains("no mirror"), "{error}");
        assert!(!table.is_loaded("[Lsamples/Failing;"));
        assert!(table.all().is_empty());

        // and the name is free for a class that is made complete
        let again = class_of_its_own("[Lsamples/Failing;");
        let (klass_id, _name, defined) = table
            .define(&again, |_klass_id| again.inject_mirror_clazz_ref(7))
            .unwrap();
        assert!(Arc::ptr_eq(&defined, &again));
        assert!(Arc::ptr_eq(&table.get_by_id(klass_id).unwrap(), &again));
    }
    #[test]
    fn should_keep_the_slash_in_the_name_of_an_array_of_a_hidden_class() {
        let table = LoadedClasses::default();
        let hidden = Arc::new(JavaClass::synthetic(
            "samples/Main/0x01".to_string(),
            "samples.Main/0x01".to_string(),
            None,
            IndexSet::default(),
        ));
        hidden.mark_hidden();
        table.define(&hidden, |_klass_id| Ok(())).unwrap();

        let array = table.make_array_class("[[Lsamples/Main/0x01;");
        assert_eq!(array.this_class_name(), "[[Lsamples/Main/0x01;");
        assert_eq!(array.external_name(), "[[Lsamples.Main/0x01;");
        assert!(!array.is_hidden());
        assert_eq!(
            table.make_array_class("[Lsamples/Other;").external_name(),
            "[Lsamples.Other;"
        );
        assert_eq!(table.make_array_class("[[I").external_name(), "[[I");
    }
}
