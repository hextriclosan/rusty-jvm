use crate::vm::error::Result;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::method_area::method_area::with_method_area;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use crate::vm::system_native::throwable;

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

/// The name of the module that the class `class_name` is in, and its version if it has one. `None`
/// for the unnamed module.
pub(crate) fn module_and_version_of(class_name: &str) -> Result<Option<(String, Option<String>)>> {
    let class_ref = CLASSES.get(class_name)?.mirror_clazz_ref()?;
    let module_ref = MODULE_OF_A_CLASS.reference(class_ref)?;
    let name_ref = match module_ref {
        0 => 0,
        _ => NAME_OF_A_MODULE.reference(module_ref)?,
    };
    if name_ref == 0 {
        return Ok(None);
    }
    let version = with_method_area(|area| area.modules().version_of(module_ref));
    Ok(Some((get_utf8_string_by_ref(name_ref)?, version)))
}

/// `java.lang.StackTraceElement.initStackTraceElements([Ljava/lang/StackTraceElement;Ljava/lang/Object;I)V`
///
/// Fills in the first `depth` elements of `element_array_ref` by the frames of the backtrace
/// `backtrace_ref` ([`build_backtrace`](super::throwable::build_backtrace)). A backtrace has
/// of a frame only what the frame gave when the trace was taken. The rest is found here, by
/// the names of the class and of the method: the mirror of the class, its source file, and
/// where it is from.
pub(crate) fn init_stack_trace_elements(
    element_array_ref: i32,
    backtrace_ref: i32,
    depth: i32,
) -> Result<()> {
    for index in 0..depth {
        let frame = throwable::frame_of(backtrace_ref, index)?;
        let method = frame.method();
        let line_number = if frame.is_native() {
            NATIVE_MARKER
        } else {
            as_java(frame.line_number())
        };
        let element_ref = HEAP.get_array_value(element_array_ref, index)?[0];
        fill_in(
            element_ref,
            method.class_name(),
            method.method_name(),
            line_number,
        )?;
    }

    Ok(())
}

/// The number of a line as a `StackTraceElement` has it: -1 for no line, which a method without a
/// table of lines gives as 0.
fn as_java(line_number: u16) -> i32 {
    match line_number {
        0 => -1,
        line_number => i32::from(line_number),
    }
}

/// `java.lang.StackTraceElement.initStackTraceElement(Ljava/lang/StackTraceElement;Ljava/lang/StackFrameInfo;)V`
///
/// Fills in `element_ref` by the frame that a stack walk gave as `stack_frame_info_ref`
/// ([`stack_walker`](super::stack_walker)): its method, and the instruction it was at.
pub(crate) fn init_stack_trace_element(element_ref: i32, stack_frame_info_ref: i32) -> Result<()> {
    let (method, bci) = super::stack_walker::method_and_bci_of(stack_frame_info_ref)?;
    let line_number = if method.is_native() {
        NATIVE_MARKER
    } else {
        as_java(method.frame_method().line_at(bci))
    };
    fill_in(
        element_ref,
        method.class_name(),
        method.name_signature(),
        line_number,
    )
}

/// Fills in the element `element_ref` for a frame of the method `method_name`, a name with
/// its descriptor, of the class `class_name`, at the line `line_number` of its source. The
/// rest is found here by those names: the mirror of the class, its source file, and where
/// it is from.
fn fill_in(element_ref: i32, class_name: &str, method_name: &str, line_number: i32) -> Result<()> {
    {
        let klass = CLASSES.get(class_name)?;
        let class_ref = klass.mirror_clazz_ref()?;
        let class_name_ref = {
            let external_name = klass.external_name();
            StringPoolHelper::get_string(external_name)?
        };

        let method_name_ref = {
            // without its descriptor
            let method_name = method_name.split(':').next().unwrap_or_default();
            StringPoolHelper::get_string(method_name)?
        };

        let file_name_ref = {
            let source_file = klass.source_file().as_deref().unwrap_or("Unknown");
            StringPoolHelper::get_string(source_file)?
        };

        let origin = Origin::of(class_ref)?;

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
