use crate::vm::error::Error;
use crate::vm::JAVA_HOME;
#[cfg(not(target_os = "linux"))]
use os_info::Version::Semantic;
use std::env;
use std::string::ToString;
use std::sync::LazyLock;

pub(crate) fn is_bigendian() -> bool {
    #[cfg(target_endian = "big")]
    {
        true
    }
    #[cfg(not(target_endian = "big"))]
    {
        false
    }
}

pub(crate) fn endianness() -> &'static str {
    #[cfg(target_endian = "big")]
    {
        "big"
    }
    #[cfg(not(target_endian = "big"))]
    {
        "little"
    }
}

pub(crate) fn unicode_encoding() -> &'static str {
    // HotSpot tests `BYTE_ORDER == _LITTLE_ENDIAN` on macOS, which lacks `_LITTLE_ENDIAN`, so
    // it reports UnicodeBig there despite the little-endian CPUs
    if is_bigendian() || cfg!(target_os = "macos") {
        "UnicodeBig"
    } else {
        "UnicodeLittle"
    }
}

pub(crate) fn line_separator() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "\r\n"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "\n"
    }
}

pub(crate) fn path_separator() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        ";"
    }
    #[cfg(not(target_os = "windows"))]
    {
        ":"
    }
}

pub(crate) fn file_separator() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "\\"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "/"
    }
}

#[cfg(windows)]
fn windows_encoding(code_page: u32) -> String {
    match code_page {
        0 | 65001 => "UTF-8".to_string(),
        950 if windows_has_hkscs() => "MS950_HKSCS_XP".to_string(),
        936 if windows_has_gb18030() => "GB18030".to_string(),
        // JDK 27 names it like the other code pages here (JDK-8230421)
        936 if jdk_feature_version().is_some_and(|version| version < 27) => "GBK".to_string(),
        874 | 932 | 936 | 949 | 950 | 1361 => format!("MS{code_page}"),
        54936 => "GB18030".to_string(),
        _ => format!("Cp{code_page}"),
    }
}

/// Traditional Chinese Windows with the HKSCS patch maps MS950 0xFA41 to U+92DB instead of U+E001
#[cfg(windows)]
fn windows_has_hkscs() -> bool {
    use winapi::um::stringapiset::MultiByteToWideChar;
    use winapi::um::winnls::CP_ACP;

    let mb_char = [0xFAu8 as i8, 0x41];
    let mut unicode_char = 0u16;
    let converted =
        unsafe { MultiByteToWideChar(CP_ACP, 0, mb_char.as_ptr(), 2, &mut unicode_char, 1) };
    converted != 0 && unicode_char == 0x92DB
}

/// Simplified Chinese Windows with the GB18030 patch has code page 54936 and the SimSun18030 font
#[cfg(windows)]
fn windows_has_gb18030() -> bool {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use winapi::shared::minwindef::MAX_PATH;
    use winapi::um::sysinfoapi::GetWindowsDirectoryW;
    use winapi::um::winnls::IsValidCodePage;

    if unsafe { IsValidCodePage(54936) } == 0 {
        return false;
    }
    let mut buffer = [0u16; MAX_PATH + 1];
    let len = unsafe { GetWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len > buffer.len() {
        return false;
    }
    PathBuf::from(OsString::from_wide(&buffer[..len]))
        .join("Fonts")
        .join("SimSun18030.ttc")
        .is_file()
}

#[cfg(windows)]
static WINDOWS_ENCODING: LazyLock<String> =
    LazyLock::new(|| windows_encoding(unsafe { winapi::um::winnls::GetACP() }));

/// The feature version of the JDK under `JAVA_HOME`, from the `JAVA_VERSION` of its `release` file:
/// 27 for `JAVA_VERSION="27.0.1"`.
pub(crate) fn jdk_feature_version() -> Option<u32> {
    feature_version_of(&release()?)
}

/// The version of the JDK, such as `26.0.2`.
pub(crate) fn jdk_version() -> Option<String> {
    version_of(&release()?).map(str::to_string)
}

fn release() -> Option<String> {
    std::fs::read_to_string(JAVA_HOME.get()?.join("release")).ok()
}

fn version_of(release: &str) -> Option<&str> {
    let version = release
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))?;
    Some(version.trim_matches('"'))
}

fn feature_version_of(release: &str) -> Option<u32> {
    let version = version_of(release)?;
    version.split(['.', '-', '+']).next()?.parse().ok()
}

pub(crate) fn sun_jnu_encoding() -> &'static str {
    if cfg!(target_os = "macos") {
        "UTF-8"
    } else {
        native_encoding()
    }
}

pub(crate) fn native_encoding() -> &'static str {
    #[cfg(windows)]
    {
        &WINDOWS_ENCODING
    }
    #[cfg(unix)]
    {
        super::locale::native_encoding()
    }
}

pub(crate) fn stdin_encoding() -> Option<&'static str> {
    STREAM_ENCODINGS[0].as_deref()
}

pub(crate) fn stdout_encoding() -> Option<&'static str> {
    STREAM_ENCODINGS[1].as_deref()
}

pub(crate) fn stderr_encoding() -> Option<&'static str> {
    STREAM_ENCODINGS[2].as_deref()
}

#[cfg(unix)]
static STREAM_ENCODINGS: LazyLock<[Option<String>; 3]> = LazyLock::new(|| {
    use std::io::IsTerminal;

    [
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        std::io::stderr().is_terminal(),
    ]
    .map(|terminal| terminal.then(|| native_encoding().to_string()))
});

#[cfg(windows)]
static STREAM_ENCODINGS: LazyLock<[Option<String>; 3]> = LazyLock::new(|| {
    use winapi::um::consoleapi::{GetConsoleCP, GetConsoleOutputCP};
    use winapi::um::fileapi::GetFileType;
    use winapi::um::handleapi::INVALID_HANDLE_VALUE;
    use winapi::um::processenv::GetStdHandle;
    use winapi::um::winbase::{
        FILE_TYPE_CHAR, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };

    [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|descriptor| unsafe {
        let handle = GetStdHandle(descriptor);
        if handle == INVALID_HANDLE_VALUE || GetFileType(handle) != FILE_TYPE_CHAR {
            return None;
        }
        let code_page = if descriptor == STD_INPUT_HANDLE {
            GetConsoleCP()
        } else {
            GetConsoleOutputCP()
        };
        match code_page {
            0 => None,
            65001 => Some("UTF-8".to_string()),
            874..=950 => Some(format!("ms{code_page}")),
            _ => Some(format!("cp{code_page}")),
        }
    })
});

/// What `uname` calls the system, and its release: `Linux` and `6.8.0-45-generic`.
#[cfg(target_os = "linux")]
static UNAME: LazyLock<Option<(String, String)>> = LazyLock::new(|| {
    use nix::libc::{c_char, uname, utsname};
    use std::ffi::CStr;

    let text = |field: &[c_char]| {
        // SAFETY: the system ends each of its names with a zero.
        let name = unsafe { CStr::from_ptr(field.as_ptr()) };
        name.to_string_lossy().into_owned()
    };
    // SAFETY: the system fills the structure, which is of bytes only.
    unsafe {
        let mut names: utsname = std::mem::zeroed();
        (uname(&mut names) >= 0).then(|| (text(&names.sysname), text(&names.release)))
    }
});

#[cfg(target_os = "linux")]
static OS_VERSION: LazyLock<String> = LazyLock::new(|| match UNAME.as_ref() {
    Some((_, release)) => release.clone(),
    None => "unknown".to_string(),
});

#[cfg(not(target_os = "linux"))]
static OS_VERSION: LazyLock<String> = LazyLock::new(|| match os_info::get().version() {
    Semantic(major, minor, patch) => system_version(*major, *minor, *patch),
    _ => "0.0.0".to_string(),
});

/// The version of the system as the JDK writes it: Windows without its build, and macOS without
/// a third number that is zero.
#[cfg(not(target_os = "linux"))]
fn system_version(major: u64, minor: u64, patch: u64) -> String {
    if cfg!(windows) || patch == 0 {
        format!("{major}.{minor}")
    } else {
        format!("{major}.{minor}.{patch}")
    }
}

pub(crate) fn os_version() -> &'static str {
    &OS_VERSION
}

#[cfg(target_os = "linux")]
static OS_NAME: LazyLock<&'static str> = LazyLock::new(|| match UNAME.as_ref() {
    Some((name, _)) => name,
    None => "unknown",
});

#[cfg(target_os = "macos")]
static OS_NAME: LazyLock<&'static str> = LazyLock::new(|| "Mac OS X");

#[cfg(windows)]
static OS_NAME: LazyLock<&'static str> = LazyLock::new(|| {
    let info = os_info::get();
    let build = match info.version() {
        Semantic(_, _, build) => *build,
        _ => 0,
    };
    let server = info
        .edition()
        .is_some_and(|edition| edition.contains("Server"));
    windows_name(build, server)
});

/// The name of a Windows of version 10.0, which is told by its build.
#[cfg(windows)]
fn windows_name(build: u64, server: bool) -> &'static str {
    match (server, build) {
        (false, 22000..) => "Windows 11",
        (false, _) => "Windows 10",
        (true, 26040..) => "Windows Server 2025",
        (true, 20348..) => "Windows Server 2022",
        (true, 17763..) => "Windows Server 2019",
        (true, _) => "Windows Server 2016",
    }
}

pub(crate) fn os_name() -> &'static str {
    &OS_NAME
}

/// The JDK build names the CPU for `os.arch` (`OPENJDK_TARGET_CPU_OSARCH`), and Windows knows
/// only `amd64` and `aarch64`
pub(crate) fn os_arch() -> &'static str {
    if cfg!(windows) {
        return match env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "aarch64",
            _ => "unknown",
        };
    }
    match env::consts::ARCH {
        "x86_64" if cfg!(target_pointer_width = "32") => "x32",
        "x86_64" if cfg!(target_os = "macos") => "x86_64",
        "x86_64" => "amd64",
        "x86" if cfg!(target_os = "linux") => "i386",
        "powerpc" => "ppc",
        "powerpc64" if cfg!(target_endian = "little") => "ppc64le",
        "powerpc64" => "ppc64",
        "mips" if cfg!(target_endian = "little") => "mipsel",
        "mips64" if cfg!(target_endian = "little") => "mips64el",
        "sparc64" => "sparcv9",
        architecture => architecture,
    }
}

/// `sun.cpu.isalist`, which only Windows has.
pub(crate) fn cpu_isalist() -> Option<&'static str> {
    (cfg!(windows) && env::consts::ARCH == "x86_64").then_some("amd64")
}

/// `sun.os.patch.level`, the service pack of Windows: one of version 10.0 has none.
pub(crate) fn os_patch_level() -> Option<&'static str> {
    cfg!(windows).then_some("")
}

pub(crate) fn data_model() -> &'static str {
    if cfg!(target_pointer_width = "64") {
        "64"
    } else {
        "32"
    }
}

static USER_DIR: LazyLock<String> = LazyLock::new(|| {
    let current_dir = env::current_dir().expect("Failed to get current directory");
    current_dir.display().to_string()
});
pub(crate) fn user_dir() -> &'static str {
    &USER_DIR
}

/// The password database entry of the real user, which HotSpot reads the user properties from
#[cfg(unix)]
static PASSWD_ENTRY: LazyLock<Option<nix::unistd::User>> = LazyLock::new(|| {
    nix::unistd::User::from_uid(nix::unistd::getuid())
        .ok()
        .flatten()
});

#[cfg(unix)]
static USER_NAME: LazyLock<String> = LazyLock::new(|| match PASSWD_ENTRY.as_ref() {
    Some(entry) => entry.name.clone(),
    None => "?".to_string(),
});

#[cfg(windows)]
static USER_NAME: LazyLock<String> = LazyLock::new(|| {
    use winapi::shared::winerror::ERROR_INSUFFICIENT_BUFFER;
    use winapi::um::errhandlingapi::GetLastError;
    use winapi::um::winbase::GetUserNameW;

    // like OpenJDK, %USERNAME% first, as GetUserNameW is expensive
    if let Some(name) = env::var_os("USERNAME").filter(|name| !name.is_empty()) {
        return name.to_string_lossy().into_owned();
    }
    let mut length = 0;
    if unsafe { GetUserNameW(std::ptr::null_mut(), &mut length) } != 0
        || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER
    {
        return "unknown".to_string();
    }
    let mut name = vec![0u16; length as usize];
    if unsafe { GetUserNameW(name.as_mut_ptr(), &mut length) } == 0 {
        return "unknown".to_string();
    }
    // the length counts the terminating null
    String::from_utf16_lossy(&name[..(length as usize).saturating_sub(1)])
});

pub(crate) fn user_name() -> &'static str {
    &USER_NAME
}

/// The home directory the OS reports: macOS asks Foundation, which also honors `CFFIXED_USER_HOME`
#[cfg(target_os = "macos")]
fn os_user_home() -> Option<String> {
    objc2::rc::autoreleasepool(|_| Some(objc2_foundation::NSHomeDirectory().to_string()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn os_user_home() -> Option<String> {
    PASSWD_ENTRY
        .as_ref()
        .map(|entry| entry.dir.to_string_lossy().into_owned())
}

#[cfg(unix)]
static USER_HOME: LazyLock<String> = LazyLock::new(|| {
    // like OpenJDK, $HOME only stands in for a missing home directory or one shorter than two
    // characters, such as `/`
    match os_user_home() {
        Some(home) if home.len() >= 2 => home,
        _ => env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map_or_else(
                || "?".to_string(),
                |home| home.to_string_lossy().into_owned(),
            ),
    }
});

#[cfg(windows)]
static USER_HOME: LazyLock<String> = LazyLock::new(|| {
    use winapi::um::combaseapi::CoTaskMemFree;
    use winapi::um::knownfolders::FOLDERID_Profile;
    use winapi::um::shlobj::{SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY};

    let mut path = std::ptr::null_mut();
    let result = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_Profile,
            KF_FLAG_DONT_VERIFY,
            std::ptr::null_mut(),
            &mut path,
        )
    };
    let home = (result >= 0).then(|| {
        let length = (0..).take_while(|&i| unsafe { *path.add(i) } != 0).count();
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(path, length) })
    });
    unsafe { CoTaskMemFree(path.cast()) };
    home.unwrap_or_else(|| "C:\\".to_string())
});

pub(crate) fn user_home() -> &'static str {
    &USER_HOME
}

/// The directory of the system for temporary files, whatever `TMPDIR` says: as on HotSpot, whose
/// tools look there for the files of a VM.
#[cfg(not(target_os = "macos"))]
static TMP_DIR: LazyLock<String> = LazyLock::new(|| {
    if cfg!(windows) {
        env::temp_dir().display().to_string()
    } else {
        "/tmp".to_string()
    }
});

#[cfg(target_os = "macos")]
static TMP_DIR: LazyLock<String> = LazyLock::new(|| {
    use nix::libc::{confstr, _CS_DARWIN_USER_TEMP_DIR};

    let mut path = [0u8; nix::libc::PATH_MAX as usize];
    // SAFETY: the call writes `path.len()` bytes at most.
    let length = unsafe {
        confstr(
            _CS_DARWIN_USER_TEMP_DIR,
            path.as_mut_ptr().cast(),
            path.len(),
        )
    };
    match length {
        0 => "/tmp/".to_string(),
        // with the zero at its end
        length => String::from_utf8_lossy(&path[..length.min(path.len()) - 1]).into_owned(),
    }
});

pub(crate) fn tmp_dir() -> &'static str {
    &TMP_DIR
}
static JAVA_HOME_PROP: LazyLock<String> = LazyLock::new(|| {
    JAVA_HOME
        .get()
        .expect("JAVA_HOME is not initialized")
        .to_str()
        .ok_or_else(|| {
            let invalid_path = JAVA_HOME.get().unwrap().as_os_str().to_string_lossy();
            let msg = format!("Failed to convert JAVA_HOME to UTF-8: {:?}", invalid_path);
            Error::new_execution(&msg)
        })
        .unwrap()
        .to_string()
});
pub(crate) fn java_home() -> &'static str {
    &JAVA_HOME_PROP
}

static SUN_BOOT_LIBRARY_PATH: LazyLock<String> = LazyLock::new(|| {
    let dir = if cfg!(target_os = "windows") {
        "bin"
    } else {
        "lib"
    };
    format!("{}{}{}", &*JAVA_HOME_PROP, file_separator(), dir)
});
pub(crate) fn sun_boot_library_path() -> &'static str {
    &SUN_BOOT_LIBRARY_PATH
}

static LIBRARY_PATH: LazyLock<String> = LazyLock::new(|| {
    default_library_path(|name| {
        env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })
});
pub(crate) fn library_path() -> &'static str {
    &LIBRARY_PATH
}

/// The directories of native libraries where the program names none by `-Djava.library.path`:
/// what `variable` gives of the environment, then those of the system.
pub(crate) fn default_library_path(variable: impl Fn(&str) -> Option<String>) -> String {
    let mut directories = Vec::new();
    if cfg!(windows) {
        directories.extend(
            env::current_exe()
                .ok()
                .and_then(|file| Some(file.parent()?.display().to_string())),
        );
        if let Some(windows) = variable("SystemRoot") {
            directories.push(format!("{windows}\\Sun\\Java\\bin"));
            directories.push(format!("{windows}\\system32"));
            directories.push(windows);
        }
        directories.extend(variable("PATH"));
        directories.push(".".to_string());
    } else if cfg!(target_os = "macos") {
        directories.extend(variable("JAVA_LIBRARY_PATH"));
        directories.extend(variable("DYLD_LIBRARY_PATH"));
        directories.extend(variable("HOME").map(|home| format!("{home}/Library/Java/Extensions")));
        directories.push(
            "/Library/Java/Extensions:/Network/Library/Java/Extensions:\
             /System/Library/Java/Extensions:/usr/lib/java:."
                .to_string(),
        );
    } else {
        directories.extend(variable("LD_LIBRARY_PATH"));
        directories.push("/usr/java/packages/lib:/usr/lib64:/lib64:/lib:/usr/lib".to_string());
    }
    directories.join(path_separator())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_the_version_of_the_jdk() {
        let of = |version: &str| {
            feature_version_of(&format!("IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"{version}\"\n"))
        };
        assert_eq!(of("25.0.4.1"), Some(25));
        assert_eq!(of("27-ea"), Some(27));
        assert_eq!(feature_version_of("IMPLEMENTOR=\"x\"\n"), None);
    }

    #[test]
    fn should_look_for_libraries_where_the_environment_says_first() {
        let named_by = if cfg!(windows) {
            "PATH"
        } else if cfg!(target_os = "macos") {
            "DYLD_LIBRARY_PATH"
        } else {
            "LD_LIBRARY_PATH"
        };
        let plain = default_library_path(|_| None);
        let path = default_library_path(|name| (name == named_by).then(|| "named".to_string()));
        let mut expected: Vec<&str> = plain.split(path_separator()).collect();
        // on Windows the directories of the system go before those of `PATH`
        expected.insert(if cfg!(windows) { 1 } else { 0 }, "named");
        assert_eq!(path.split(path_separator()).collect::<Vec<_>>(), expected);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn should_write_the_version_of_the_system_as_the_jdk_does() {
        let expected = if cfg!(windows) { "10.0" } else { "10.0.7" };
        assert_eq!(system_version(10, 0, 7), expected);
        assert_eq!(system_version(26, 1, 0), "26.1");
    }

    #[cfg(windows)]
    #[test]
    fn should_name_windows_by_its_build() {
        assert_eq!(windows_name(19045, false), "Windows 10");
        assert_eq!(windows_name(22631, false), "Windows 11");
        assert_eq!(windows_name(17763, true), "Windows Server 2019");
        assert_eq!(windows_name(20348, true), "Windows Server 2022");
        assert_eq!(windows_name(26100, true), "Windows Server 2025");
    }

    #[cfg(windows)]
    #[test]
    fn should_map_windows_code_pages_to_java_charset_names() {
        assert_eq!(windows_encoding(0), "UTF-8");
        assert_eq!(windows_encoding(65001), "UTF-8");
        assert_eq!(windows_encoding(932), "MS932");
        assert_eq!(windows_encoding(54936), "GB18030");
        assert_eq!(windows_encoding(1251), "Cp1251");
    }
}
