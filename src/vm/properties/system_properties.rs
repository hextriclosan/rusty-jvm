use crate::vm::error::{Error, Result};
use crate::vm::jit;
use crate::vm::properties::classpath::classpath;
use crate::vm::system_native::properties_provider::locale::{display_locale, format_locale};
use crate::vm::system_native::properties_provider::properties::{
    cpu_isalist, data_model, endianness, file_separator, java_home, jdk_feature_version,
    library_path, line_separator, native_encoding, os_arch, os_name, os_patch_level, os_version,
    path_separator, stderr_encoding, stdin_encoding, stdout_encoding, sun_boot_library_path,
    sun_jnu_encoding, tmp_dir, unicode_encoding, user_dir, user_home, user_name,
};
use crate::Arguments;
use indexmap::IndexMap;
use once_cell::sync::OnceCell;
use std::sync::LazyLock;

static DEFAULT_PLATFORM_PROPERTIES: LazyLock<IndexMap<&str, Option<&str>>> = LazyLock::new(|| {
    IndexMap::from([
        ("display.country", display_locale().country.as_deref()),
        ("display.language", display_locale().language.as_deref()),
        ("display.script", display_locale().script.as_deref()),
        ("display.variant", display_locale().variant.as_deref()),
        ("file.separator", Some(file_separator())),
        ("format.country", format_locale().country.as_deref()),
        ("format.language", format_locale().language.as_deref()),
        ("format.script", format_locale().script.as_deref()),
        ("format.variant", format_locale().variant.as_deref()),
        // The VM does not read the proxies of the system: a program names its own by `-D`.
        ("ftp.nonProxyHosts", None),
        ("ftp.proxyHost", None),
        ("ftp.proxyPort", None),
        ("http.nonProxyHosts", None),
        ("http.proxyHost", None),
        ("http.proxyPort", None),
        ("https.proxyHost", None),
        ("https.proxyPort", None),
        ("java.io.tmpdir", Some(tmp_dir())),
        ("line.separator", Some(line_separator())),
        ("native.encoding", Some(native_encoding())),
        ("os.arch", Some(os_arch())),
        ("os.name", Some(os_name())),
        ("os.version", Some(os_version())),
        ("path.separator", Some(path_separator())),
        ("socksNonProxyHosts", None),
        ("socksProxyHost", None),
        ("socksProxyPort", None),
        ("stderr.encoding", stderr_encoding()),
        ("stdin.encoding", stdin_encoding()),
        ("stdout.encoding", stdout_encoding()),
        ("sun.arch.abi", None),
        ("sun.arch.data.model", Some(data_model())),
        ("sun.cpu.endian", Some(endianness())),
        ("sun.cpu.isalist", cpu_isalist()),
        ("sun.io.unicode.encoding", Some(unicode_encoding())),
        ("sun.jnu.encoding", Some(sun_jnu_encoding())),
        ("sun.os.patch.level", os_patch_level()),
        ("user.dir", Some(user_dir())),
        ("user.home", Some(user_home())),
        ("user.name", Some(user_name())),
    ])
});

/// What the VM tells of itself and of its start.
fn default_vm_properties(arguments: &Arguments) -> IndexMap<String, String> {
    let info = if jit::on() {
        "mixed mode"
    } else {
        "interpreted mode"
    };
    let command = std::iter::once(arguments.entry_point())
        .chain(arguments.program_args())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let mut properties = IndexMap::from(
        [
            ("java.home", java_home()),
            ("sun.boot.library.path", sun_boot_library_path()),
            ("java.class.path", classpath()),
            ("java.library.path", library_path()),
            (
                "java.vm.specification.name",
                "Java Virtual Machine Specification",
            ),
            ("java.vm.specification.vendor", "Oracle Corporation"),
            ("java.vm.name", env!("CARGO_PKG_NAME")),
            ("java.vm.vendor", env!("CARGO_PKG_NAME")),
            ("java.vm.version", env!("CARGO_PKG_VERSION")),
            ("java.vm.info", info),
            ("jdk.debug", "release"),
            ("sun.java.command", &command),
            ("sun.java.launcher", "SUN_STANDARD"),
        ]
        .map(|(key, value)| (key.to_string(), value.to_string())),
    );
    if jit::on() {
        // a bean tells of the compiler if this property names one
        let compiler = concat!(env!("CARGO_PKG_NAME"), " Cranelift Compiler");
        properties.insert("sun.management.compiler".to_string(), compiler.to_string());
    }
    if let Some(version) = jdk_feature_version() {
        properties.insert(
            "java.vm.specification.version".to_string(),
            version.to_string(),
        );
    }
    properties
}

/// The platform properties, in the order of `SystemProps.Raw`. A `None` value is null there.
pub static OVERRIDDEN_PLATFORM_PROPERTIES: OnceCell<IndexMap<String, Option<String>>> =
    OnceCell::new();
pub static OVERRIDDEN_VM_PROPERTIES: OnceCell<IndexMap<String, String>> = OnceCell::new();

/// Like HotSpot, every `-D` property goes with the VM properties, and the platform properties stay
/// what the host gives: `SystemProps` lets the former win for most keys, but not for the
/// encodings the platform defines, such as `native.encoding`, and it prefers `-Dstdout.encoding`
/// to `-Dsun.stdout.encoding` only when the former is among the VM properties.
///
/// The options of the compiler are read before: a property tells whether it is on.
pub fn init_system_properties(arguments: &Arguments) -> Result<()> {
    let overridden_platform_props: IndexMap<String, Option<String>> = DEFAULT_PLATFORM_PROPERTIES
        .iter()
        .map(|(key, value)| (key.to_string(), value.map(str::to_string)))
        .collect();
    let mut overridden_vm_props = default_vm_properties(arguments);
    overridden_vm_props.extend(arguments.system_properties().clone());

    OVERRIDDEN_PLATFORM_PROPERTIES
        .set(overridden_platform_props)
        .map_err(|existing_value| {
            Error::new_execution(&format!(
                "OVERRIDDEN_PLATFORM_PROPERTIES already initialized: {existing_value:?}"
            ))
        })?;
    OVERRIDDEN_VM_PROPERTIES
        .set(overridden_vm_props)
        .map_err(|existing_value| {
            Error::new_execution(&format!(
                "OVERRIDDEN_VM_PROPERTIES already initialized: {existing_value:?}"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::properties::resolve_classpath;
    use crate::vm::JAVA_HOME;
    use std::path::PathBuf;

    #[test]
    fn test_init_system_properties() {
        JAVA_HOME.set(PathBuf::from("default_java_home")).unwrap();
        resolve_classpath(&crate::Arguments::default()).unwrap();
        let mut arguments = Arguments::new_with_entry_point("samples.Main".to_string());
        arguments.program_args = vec!["one".to_string(), "two".to_string()];
        arguments.system_properties = IndexMap::from([
            ("os.name".to_string(), "new_os_name".to_string()),
            ("java.home".to_string(), "new_java_home".to_string()),
            ("other.property".to_string(), "other_value".to_string()),
        ]);

        assert!(init_system_properties(&arguments).is_ok());
        assert!(OVERRIDDEN_VM_PROPERTIES.get().is_some());
        assert!(OVERRIDDEN_PLATFORM_PROPERTIES.get().is_some());

        let platform_properties = OVERRIDDEN_PLATFORM_PROPERTIES.get().unwrap();
        let vm_properties = OVERRIDDEN_VM_PROPERTIES.get().unwrap();
        assert_eq!(
            platform_properties.get("os.name"),
            Some(&Some(os_name().to_string()))
        );
        assert_eq!(platform_properties.len(), 40);

        let boot_library_path = if cfg!(windows) {
            "default_java_home\\bin"
        } else {
            "default_java_home/lib"
        };
        for (key, value) in [
            // what the options give goes before what the VM has
            ("java.home", "new_java_home"),
            ("os.name", "new_os_name"),
            ("other.property", "other_value"),
            ("sun.boot.library.path", boot_library_path),
            ("java.class.path", "."),
            ("sun.java.command", "samples.Main one two"),
            ("java.vm.name", "rusty-jvm"),
        ] {
            assert_eq!(vm_properties.get(key).map(String::as_str), Some(value));
        }
        // the JDK at `default_java_home` is not there, so nothing tells its version
        assert_eq!(vm_properties.get("java.vm.specification.version"), None);
        // a property that the system does not have is none, and not some text
        assert_eq!(platform_properties.get("http.proxyHost"), Some(&None));
    }
}
