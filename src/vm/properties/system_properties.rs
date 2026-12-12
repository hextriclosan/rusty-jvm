use crate::vm::error::{Error, Result};
use crate::vm::properties::classpath::classpath;
use crate::vm::system_native::properties_provider::locale::{display_locale, format_locale};
use crate::vm::system_native::properties_provider::properties::{
    data_model, endianness, file_separator, java_home, line_separator, native_encoding, os_arch,
    os_name, os_version, path_separator, stderr_encoding, stdin_encoding, stdout_encoding,
    sun_boot_library_path, sun_jnu_encoding, tmp_dir, unicode_encoding, user_dir, user_home,
    user_name,
};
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
        ("ftp.nonProxyHosts", Some("ftp.nonProxyHosts_VALUE")),
        ("ftp.proxyHost", Some("ftp.proxyHost_VALUE")),
        ("ftp.proxyPort", Some("ftp.proxyPort_VALUE")),
        ("http.nonProxyHosts", Some("http.nonProxyHosts_VALUE")),
        ("http.proxyHost", Some("http.proxyHost_VALUE")),
        ("http.proxyPort", Some("http.proxyPort_VALUE")),
        ("https.proxyHost", Some("https.proxyHost_VALUE")),
        ("https.proxyPort", Some("https.proxyPort_VALUE")),
        ("java.io.tmpdir", Some(tmp_dir())),
        ("line.separator", Some(line_separator())),
        ("native.encoding", Some(native_encoding())),
        ("os.arch", Some(os_arch())),
        ("os.name", Some(os_name())),
        ("os.version", Some(os_version())),
        ("path.separator", Some(path_separator())),
        ("socksNonProxyHosts", Some("socksNonProxyHosts_VALUE")),
        ("socksProxyHost", Some("socksProxyHost_VALUE")),
        ("socksProxyPort", Some("socksProxyPort_VALUE")),
        ("stderr.encoding", stderr_encoding()),
        ("stdin.encoding", stdin_encoding()),
        ("stdout.encoding", stdout_encoding()),
        ("sun.arch.abi", Some("sun.arch.abi_VALUE")),
        ("sun.arch.data.model", Some(data_model())),
        ("sun.cpu.endian", Some(endianness())),
        ("sun.cpu.isalist", Some("sun.cpu.isalist_VALUE")),
        ("sun.io.unicode.encoding", Some(unicode_encoding())),
        ("sun.jnu.encoding", Some(sun_jnu_encoding())),
        ("sun.os.patch.level", Some("sun.os.patch.level_VALUE")),
        ("user.dir", Some(user_dir())),
        ("user.home", Some(user_home())),
        ("user.name", Some(user_name())),
    ])
});

static DEFAULT_VM_PROPERTIES: LazyLock<IndexMap<&str, &str>> = LazyLock::new(|| {
    IndexMap::from([
        ("java.home", java_home()),
        ("sun.boot.library.path", sun_boot_library_path()),
        ("java.class.path", classpath()),
    ])
});

/// The platform properties, in the order of `SystemProps.Raw`. A `None` value is null there.
pub static OVERRIDDEN_PLATFORM_PROPERTIES: OnceCell<IndexMap<String, Option<String>>> =
    OnceCell::new();
pub static OVERRIDDEN_VM_PROPERTIES: OnceCell<IndexMap<String, String>> = OnceCell::new();

/// Like HotSpot, every `-D` property goes with the VM properties, and the platform properties stay
/// what the host gives: `SystemProps` lets the former win for most keys, but not for the
/// encodings the platform defines, such as `native.encoding`, and it prefers `-Dstdout.encoding`
/// to `-Dsun.stdout.encoding` only when the former is among the VM properties.
pub fn init_system_properties(system_properties: IndexMap<String, String>) -> Result<()> {
    let overridden_platform_props: IndexMap<String, Option<String>> = DEFAULT_PLATFORM_PROPERTIES
        .iter()
        .map(|(key, value)| (key.to_string(), value.map(str::to_string)))
        .collect();
    let mut overridden_vm_props = deep_clone(&DEFAULT_VM_PROPERTIES);
    overridden_vm_props.extend(system_properties);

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

fn deep_clone(to_clone: &IndexMap<&str, &str>) -> IndexMap<String, String> {
    to_clone
        .clone()
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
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
        let system_properties = IndexMap::from([
            ("os.name".to_string(), "new_os_name".to_string()),
            ("java.home".to_string(), "new_java_home".to_string()),
            ("other.property".to_string(), "other_value".to_string()),
        ]);

        assert!(init_system_properties(system_properties).is_ok());
        assert!(OVERRIDDEN_VM_PROPERTIES.get().is_some());
        assert!(OVERRIDDEN_PLATFORM_PROPERTIES.get().is_some());

        let platform_properties = OVERRIDDEN_PLATFORM_PROPERTIES.get().unwrap();
        let vm_properties = OVERRIDDEN_VM_PROPERTIES.get().unwrap();
        assert_eq!(
            platform_properties.get("os.name"),
            Some(&Some(os_name().to_string()))
        );
        assert_eq!(platform_properties.len(), 40);

        assert_eq!(
            vm_properties,
            &IndexMap::from([
                ("java.home".to_string(), "new_java_home".to_string()),
                (
                    "sun.boot.library.path".to_string(),
                    if cfg!(windows) {
                        "default_java_home\\bin"
                    } else {
                        "default_java_home/lib"
                    }
                    .to_string()
                ),
                ("java.class.path".to_string(), ".".to_string()),
                ("os.name".to_string(), "new_os_name".to_string()),
                ("other.property".to_string(), "other_value".to_string())
            ])
        );
    }
}
