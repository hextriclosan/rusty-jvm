# 0.2.0
## What's Changed
* `FieldModel::constant_value` holds the value of a static field's `ConstantValue` attribute as
  the new `ConstantValue` enum (`Integer`, `Float`, `Long`, `Double`, `String`). The constant has
  to be of the kind JVMS Table 4.7.2-A pairs with the field's type, or resolving the class is an
  error; on an instance field the attribute is ignored, as JVMS §4.7.2 requires.
* `ClassModel::signature`, `MethodModel::signature` and `FieldModel::signature` hold the generic
  signature from the `Signature` attribute, and `Attributes::get_signature` resolves one. The
  string is kept as recorded, neither parsed nor checked, since JVMS §4.7.9.1 leaves that to the
  class library; a signature index that does not resolve is an error.
* `FieldModel::annotations_raw` holds the raw `RuntimeVisibleAnnotations` bytes of a field, as
  `ClassModel` and `MethodModel` already do for a class and a method.
* Updated `jclassfile` to 0.7.0, whose parser applies format checking (JVMS §4.8). Breaking:
  `parse` now rejects a malformed class file with `ErrorKind::ClassFile` where it used to succeed
  and leave the defect to surface, if at all, as another `ErrorKind` while the class was resolved.
  The parser's message stays reachable through `Error::source`.
* Breaking: `ClassModel`, `MethodModel` and `FieldModel` have new public fields, so code that
  builds one of them, or destructures it without `..`, has to name the new fields.
* The errors for a method descriptor that does not resolve or does not parse now call it a
  descriptor, where they said "signature".


# 0.1.1
## What's Changed
* `Attributes::get_nest_host`, `get_nest_members` and `get_permitted_subclasses` resolve the
  `NestHost`, `NestMembers` and `PermittedSubclasses` attributes into class names, telling an
  absent attribute (`Ok(None)`) from an empty one and reporting an unresolvable class as an error.


# 0.1.0

Initial release. Extracted from the [rusty-jvm](https://github.com/hextriclosan/rusty-jvm) project,
where this postprocessing layer has been exercised against the whole OpenJDK standard library.

## What's Changed
* `parse` and `ParsedClass` turn class file bytes into a `ClassModel` with every constant-pool
  index resolved, via `into_model_with_recorded_name` for classes named by their own constant pool
  or `into_model` for callers that mint their own names, such as a JVM defining a hidden class.
* `ClassModel`, `MethodModel`, `FieldModel` and `CodeModel` carry resolved names, `jdescriptor`
  descriptors, thrown exceptions, line numbers keyed by bytecode index, and exception handlers.
* `ConstantPool` replaces a flat entry vector with typed lookups (`get_utf8`, `get_class_name`,
  `get_full_method_info`, `get_method_handle`, …), and `Attributes` groups attributes by kind.
* Typed modifiers for all five JVMS flag words: `ClassModifier`, `FieldModifier`,
  `MethodModifier`, `NestedClassModifier` and `ParameterModifier`.
* `ClassFileVersion` pairs `major` and `minor` into one ordered value with `is_preview()`, readable
  from `ParsedClass::version()` before a class is resolved.
* `CatchType` represents a catch-all handler explicitly rather than by a sentinel class name.
* `EnclosingMethodInfo` and `ParameterInfo` model the JVMS zero-index cases as `Option`, so a class
  enclosed by an initializer keeps its enclosing class and an unnamed parameter keeps its
  modifiers.
* Class files are treated as untrusted input: malformed input is reported through `Error` and
  `ErrorKind` rather than panicking.
* `jdescriptor` is re-exported, since it is part of this crate's public API. `jclassfile` is a
  private dependency and appears nowhere in it.
