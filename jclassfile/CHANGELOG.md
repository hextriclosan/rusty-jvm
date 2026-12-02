# 0.7.0

## What's Changed
* Support for `Module`, `ModulePackages` and `ModuleMainClass` attributes. Breaking: these `Attribute` variants now carry their data, so a pattern such as `Attribute::Module` becomes `Attribute::Module { .. }`.
* `parse` now applies format checking (JVMS §4.8): a class file with a predefined attribute of the wrong length, missing or extra bytes, a constant pool that breaks the constraints of JVMS §4.4, or a field or method reference with a malformed name, class or descriptor is rejected with an error. The length check has the exceptions that JVMS §4.8 makes: `StackMapTable`, `AnnotationDefault` and the six `Runtime*Annotations` attributes may be shorter than declared, but may not run past their end. Breaking: a malformed class file that used to parse is now an error.
* New `parse_unchecked`, which leaves the constant pool unchecked, for tools that have to look into a malformed class file.
* Fixed the `serde` feature, which did not compile since 0.3.0: `TargetType` now implements `Serialize` and `Deserialize`.


# 0.6.1

## What's Changed
* Added crate-level documentation, including when to prefer [`jclassmodel`](https://crates.io/crates/jclassmodel) for a resolved view over the parsed class file. Documentation only; no API or behaviour change.


# 0.6.0

## What's Changed
* Support for `RuntimeInvisibleTypeAnnotations` attribute


# 0.5.0

## What's Changed
* Support for `RuntimeInvisibleParameterAnnotations` and `SourceDebugExtension` attributes (thanks [@exoego](https://github.com/exoego))


# 0.4.0

## What's Changed
* Non-valid CESU-8 sequences are now replaced with '?' instead of raising an error.


# 0.3.0

## What's Changed
* Support for RuntimeVisibleParameterAnnotations attribute.
* Support for RuntimeVisibleTypeAnnotations attribute.
