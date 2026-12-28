use crate::vm::error::Result;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::helper::{klass, vec_to_i64};
use crate::vm::method_area::java_method::JavaMethod;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::system_native::throwable::NATIVE_METHOD;

const NATIVE_MARKER: i32 = -2;
const CLASS_NAME: &str = "java/lang/StackTraceElement";

static LOADER_OF_A_CLASS: KnownField = KnownField::new("java/lang/Class", "classLoader");
static MODULE_OF_A_CLASS: KnownField = KnownField::new("java/lang/Class", "module");
static NAME_OF_A_LOADER: KnownField = KnownField::new("java/lang/ClassLoader", "name");
static NAME_OF_A_MODULE: KnownField = KnownField::new("java/lang/Module", "name");

/// Where the class of a frame is from, as an element tells it: each a reference to a string,
/// or null.
struct Origin {
    /// The name of the class loader: null for the bootstrap loader, and for a loader that has
    /// no name.
    loader_name_ref: i32,
    /// The name of the module: null for an unnamed module.
    module_name_ref: i32,
    /// The version that the module was defined with: null for an unnamed module, and for one
    /// that has no version.
    module_version_ref: i32,
}

impl Origin {
    /// Where the class that `class_ref` mirrors is from, read off the mirror, its class
    /// loader and its module, as HotSpot reads them (`java_lang_StackTraceElement::fill_in`).
    ///
    /// The Java code of `StackTraceElement` leaves the name of a loader of the JDK and the
    /// version of a module of the JDK out of what it prints: `java.base/java.lang.String`.
    fn of(class_ref: i32) -> Result<Self> {
        let loader_ref = LOADER_OF_A_CLASS.reference(class_ref)?;
        let loader_name_ref = match loader_ref {
            0 => 0,
            _ => NAME_OF_A_LOADER.reference(loader_ref)?,
        };

        let module_ref = MODULE_OF_A_CLASS.reference(class_ref)?;
        let module_name_ref = match module_ref {
            0 => 0,
            _ => NAME_OF_A_MODULE.reference(module_ref)?,
        };
        let version = match module_name_ref {
            0 => None,
            _ => with_method_area(|area| area.modules().version_of(module_ref)),
        };
        let module_version_ref = match version {
            Some(version) => StringPoolHelper::get_string(&version)?,
            None => 0,
        };

        Ok(Self {
            loader_name_ref,
            module_name_ref,
            module_version_ref,
        })
    }
}

/// `java.lang.StackTraceElement.initStackTraceElements([Ljava/lang/StackTraceElement;Ljava/lang/Object;I)V`
pub(crate) fn init_stack_trace_elements(
    element_array_ref: i32,
    backtrace_ref: i32,
    depth: i32,
) -> Result<()> {
    // extract arrays from Object[] Throwable.backtrace
    let class_array_ref = HEAP.get_array_value(backtrace_ref, 0)?[0];
    let method_array_ref = HEAP.get_array_value(backtrace_ref, 1)?[0];
    let line_array_ref = HEAP.get_array_value(backtrace_ref, 2)?[0];
    let tag_array_ref = HEAP.get_array_value(backtrace_ref, 3)?[0];

    for index in 0..depth {
        let class_ref = HEAP.get_array_value(class_array_ref, index)?[0];

        let klass = klass(class_ref)?;
        let class_name_ref = {
            let external_name = klass.external_name();
            StringPoolHelper::get_string(external_name)?
        };

        let method_name_ref = {
            let method_ref = vec_to_i64(&HEAP.get_array_value(method_array_ref, index)?);
            let java_method = method_ref as *const JavaMethod;
            let method_name = unsafe { (*java_method).name() };
            StringPoolHelper::get_string(method_name)?
        };

        let file_name_ref = {
            let source_file = klass.source_file().as_deref().unwrap_or("Unknown");
            StringPoolHelper::get_string(source_file)?
        };

        let line_number = {
            let tag = HEAP.get_array_value(tag_array_ref, index)?[0];
            if tag == NATIVE_METHOD {
                NATIVE_MARKER
            } else {
                HEAP.get_array_value(line_array_ref, index)?[0]
            }
        };

        let origin = Origin::of(class_ref)?;

        let element_ref = HEAP.get_array_value(element_array_ref, index)?[0];
        HEAP.set_object_field_value(
            element_ref,
            CLASS_NAME,
            "classLoaderName",
            vec![origin.loader_name_ref],
        )?;
        HEAP.set_object_field_value(
            element_ref,
            CLASS_NAME,
            "moduleName",
            vec![origin.module_name_ref],
        )?;
        HEAP.set_object_field_value(
            element_ref,
            CLASS_NAME,
            "moduleVersion",
            vec![origin.module_version_ref],
        )?;
        HEAP.set_object_field_value(
            element_ref,
            CLASS_NAME,
            "declaringClassObject",
            vec![class_ref],
        )?;
        HEAP.set_object_field_value(
            element_ref,
            CLASS_NAME,
            "declaringClass",
            vec![class_name_ref],
        )?;
        HEAP.set_object_field_value(element_ref, CLASS_NAME, "methodName", vec![method_name_ref])?;
        HEAP.set_object_field_value(element_ref, CLASS_NAME, "fileName", vec![file_name_ref])?;
        HEAP.set_object_field_value(element_ref, CLASS_NAME, "lineNumber", vec![line_number])?;
    }

    Ok(())
}
