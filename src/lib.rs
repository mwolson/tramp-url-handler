//! Core URL parsing, SSH alias resolution, Elisp generation, and OS handler registration for `tramp-open`.

use std::collections::HashSet;
use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use percent_encoding::percent_decode_str;

const ALLOWED_METHODS: &[&str] = &["rpc", "sshx", "ssh", "scp", "scpx"];

/// Parsed `tramp://<method>/[user@]<host>/<absolute-path>[?kind=dir|file&line=N&col=N]` target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrampTarget {
    pub method: String,
    pub username: Option<String>,
    pub host: String,
    pub path: String,
    pub kind: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl TrampTarget {
    /// Return the Emacs TRAMP file syntax `/method:[user@]host:path`.
    pub fn tramp_path(&self) -> String {
        match &self.username {
            Some(user) => format!("/{}:{}@{}:{}", self.method, user, self.host, self.path),
            None => format!("/{}:{}:{}", self.method, self.host, self.path),
        }
    }
}

/// Error returned when parsing a URL or building Elisp fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

/// Read exact (non-wildcard) `Host` aliases from `~/.ssh/config` (or `ssh_config_path`).
pub fn read_ssh_config_aliases(ssh_config_path: Option<&Path>) -> HashSet<String> {
    let owned_default;
    let config_path = match ssh_config_path {
        Some(path) => path,
        None => {
            let Ok(home) = home_dir() else {
                return HashSet::new();
            };
            owned_default = home.join(".ssh/config");
            &owned_default
        }
    };

    let Ok(text) = fs::read_to_string(config_path) else {
        return HashSet::new();
    };

    let mut aliases = HashSet::new();
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        if !keyword.eq_ignore_ascii_case("host") {
            continue;
        }
        for token in parts {
            if token.contains(['*', '?', '!']) {
                continue;
            }
            aliases.insert(token.to_string());
        }
    }
    aliases
}

/// Strip a `.local` suffix from `host` when the short name exists in `aliases`.
pub fn resolve_host_alias(host: &str, aliases: &HashSet<String>) -> String {
    if let Some(short) = host.strip_suffix(".local") {
        if !short.is_empty() && aliases.contains(short) {
            return short.to_string();
        }
    }
    host.to_string()
}

/// Parse and validate a `tramp://` URL.
pub fn parse_tramp_url(
    raw_url: &str,
    ssh_aliases: Option<&HashSet<String>>,
    method_override: Option<&str>,
) -> Result<TrampTarget, ParseError> {
    if raw_url.is_empty() || contains_control_char(raw_url) {
        return Err(ParseError(
            "TRAMP URL must be non-empty and contain no control characters".to_string(),
        ));
    }

    let without_fragment = raw_url.split('#').next().unwrap_or(raw_url);
    let (without_query, raw_query) = match without_fragment.split_once('?') {
        Some((before, q)) => (before, Some(q)),
        None => (without_fragment, None),
    };
    let (scheme, after_scheme) = without_query
        .split_once("://")
        .ok_or_else(|| ParseError(format!("Unsupported URL scheme: {:?}", without_query)))?;

    if !scheme.eq_ignore_ascii_case("tramp") {
        return Err(ParseError(format!("Unsupported URL scheme: {:?}", scheme)));
    }

    let (raw_method_authority, raw_path) = match after_scheme.find('/') {
        Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
        None => (after_scheme, ""),
    };

    if raw_method_authority.contains('@') || raw_method_authority.contains(':') {
        return Err(ParseError(
            "Credentials and ports are not allowed in the URL authority".to_string(),
        ));
    }

    let method = method_override
        .unwrap_or(raw_method_authority)
        .to_ascii_lowercase();
    if !ALLOWED_METHODS.contains(&method.as_str()) {
        return Err(ParseError(format!(
            "Unsupported TRAMP method: {:?}",
            method
        )));
    }

    // Path shape: /[user@]host/absolute/path
    if !raw_path.starts_with('/') || raw_path.len() < 2 {
        return Err(ParseError(
            "TRAMP URL must include /[user@]host/<path>".to_string(),
        ));
    }

    let trimmed = &raw_path[1..];
    let Some(slash_index) = trimmed.find('/') else {
        return Err(ParseError(
            "TRAMP URL must include both host and absolute path".to_string(),
        ));
    };
    if slash_index == 0 {
        return Err(ParseError(
            "TRAMP URL must include both host and absolute path".to_string(),
        ));
    }

    let raw_authority = &trimmed[..slash_index];
    let raw_remote_path = &trimmed[slash_index..];

    let (username, mut host) = match raw_authority.split_once('@') {
        Some((raw_user, raw_host)) => {
            let user = decode_utf8(raw_user)?;
            let host = decode_utf8(raw_host)?;
            if user.is_empty() || contains_unsafe_authority(&user) || contains_control_char(&user) {
                return Err(ParseError(format!("Invalid TRAMP username: {:?}", user)));
            }
            (Some(user), host)
        }
        None => (None, decode_utf8(raw_authority)?),
    };

    if host.is_empty()
        || host.contains('@')
        || contains_unsafe_authority(&host)
        || contains_control_char(&host)
    {
        return Err(ParseError(format!("Invalid TRAMP host: {:?}", host)));
    }

    if let Some(aliases) = ssh_aliases {
        if !aliases.is_empty() {
            host = resolve_host_alias(&host, aliases);
        }
    }

    let mut remote_path = decode_utf8(raw_remote_path)?;
    if !remote_path.starts_with('/') || contains_control_char(&remote_path) {
        return Err(ParseError(format!(
            "Invalid TRAMP remote path: {:?}",
            remote_path
        )));
    }

    let mut kind: Option<String> = None;
    let mut line_raw: Option<String> = None;
    let mut col_raw: Option<String> = None;

    if let Some(q) = raw_query {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let Some((raw_k, raw_v)) = pair.split_once('=') else {
                continue;
            };
            let k = decode_form_component(raw_k)?;
            let v = decode_form_component(raw_v)?;
            if v.is_empty() {
                continue;
            }
            match k.as_str() {
                "kind" if kind.is_none() => kind = Some(v),
                "line" if line_raw.is_none() => line_raw = Some(v),
                "col" if col_raw.is_none() => col_raw = Some(v),
                _ => {}
            }
        }
    }

    if let Some(ref k) = kind {
        if k != "dir" && k != "file" {
            return Err(ParseError(format!("Invalid kind parameter: {:?}", k)));
        }
    }

    let mut line = parse_positive_int(line_raw.as_deref(), "line")?;
    let mut column = parse_positive_int(col_raw.as_deref(), "col")?;

    if kind.as_deref() == Some("file") && line.is_none() {
        if let Some((base, parsed_line, parsed_col)) = split_trailing_position(&remote_path) {
            remote_path = base.to_string();
            line = Some(parsed_line);
            column = parsed_col;
        }
    }

    Ok(TrampTarget {
        method,
        username,
        host,
        path: remote_path,
        kind,
        line,
        column,
    })
}

/// Escape a string as an Emacs Lisp string literal.
pub fn escape_elisp_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Build the Emacs Lisp dispatch expression for `target`.
pub fn build_elisp(target: &TrampTarget, dispatch_fn: Option<&str>) -> Result<String, ParseError> {
    let args = [
        escape_elisp_string(&target.method),
        format_optional_string(target.username.as_deref()),
        escape_elisp_string(&target.host),
        escape_elisp_string(&target.path),
        format_optional_string(target.kind.as_deref()),
        format_optional_int(target.line),
        format_optional_int(target.column),
    ]
    .join(" ");

    if let Some(fn_name) = dispatch_fn {
        if !is_valid_elisp_symbol(fn_name) {
            return Err(ParseError(format!(
                "Invalid dispatch function name: {:?}",
                fn_name
            )));
        }
        return Ok(format!(
            "(if (fboundp '{fn_name}) ({fn_name} {args}) (user-error \"tramp-url-handler: `{fn_name}' is not defined in Emacs\"))"
        ));
    }

    let fallback = build_default_elisp(target);
    Ok(format!(
        "(if (fboundp 'tramp-url-dispatch) (tramp-url-dispatch {args}) {fallback})"
    ))
}

/// Locate the `emacsclient` binary via `TRAMP_OPEN_EMACSCLIENT`, `PATH`, or standard paths.
pub fn find_emacsclient() -> Result<PathBuf, String> {
    if let Ok(override_path) = env::var("TRAMP_OPEN_EMACSCLIENT") {
        if !override_path.is_empty() {
            return Ok(PathBuf::from(override_path));
        }
    }
    if let Some(path) = find_executable_on_path("emacsclient") {
        return Ok(path);
    }
    for candidate in [
        "/opt/homebrew/bin/emacsclient",
        "/usr/local/bin/emacsclient",
        "/usr/bin/emacsclient",
    ] {
        let path = Path::new(candidate);
        if is_executable_file(path) {
            return Ok(path.to_path_buf());
        }
    }
    Err("Could not find emacsclient on PATH or standard locations".to_string())
}

/// Build the full `emacsclient` argument vector.
pub fn build_emacsclient_command(
    target: &TrampTarget,
    emacsclient: &Path,
    dispatch_fn: Option<&str>,
) -> Result<Vec<String>, ParseError> {
    Ok(vec![
        emacsclient.to_string_lossy().into_owned(),
        "--alternate-editor=".to_string(),
        "--reuse-frame".to_string(),
        "-n".to_string(),
        "--eval".to_string(),
        build_elisp(target, dispatch_fn)?,
    ])
}

/// Register the OS-level `tramp://` URL scheme handler (Linux XDG or macOS Launch Services).
pub fn install_os_handler() -> Result<(), String> {
    let home = home_dir()?;
    let local_bin = home.join(".local/bin");
    fs::create_dir_all(&local_bin)
        .map_err(|e| format!("Failed to create {}: {e}", local_bin.display()))?;

    let link_path = local_bin.join("tramp-open");
    let exe_target = resolve_install_exe("tramp-open")?;

    ensure_bin_link(&link_path, &exe_target)?;

    #[cfg(target_os = "linux")]
    install_linux(&home, &link_path)?;

    #[cfg(target_os = "macos")]
    install_macos(&home, &link_path)?;

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    return Err(format!("Unsupported OS: {}", env::consts::OS));

    Ok(())
}

fn build_default_elisp(target: &TrampTarget) -> String {
    let tramp_literal = escape_elisp_string(&target.tramp_path());
    let focus = "(select-frame-set-input-focus (selected-frame))";
    if target.kind.as_deref() == Some("file") {
        let mut steps = vec![focus.to_string(), format!("(find-file {tramp_literal})")];
        if let Some(line) = target.line {
            steps.push("(goto-char (point-min))".to_string());
            steps.push(format!("(forward-line {})", line - 1));
            if let Some(col) = target.column {
                steps.push(format!("(move-to-column {})", col - 1));
            }
        }
        return format!("(progn {})", steps.join(" "));
    }

    format!(
        "(progn {focus} \
         (let ((target {tramp_literal})) \
         (cond \
         ((not (file-directory-p target)) (find-file target)) \
         ((and (require 'magit nil t) (magit-toplevel target)) (magit-status target)) \
         (t (dired target)))))"
    )
}

fn resolve_install_exe(bin_name: &str) -> Result<PathBuf, String> {
    let current = env::current_exe().map_err(|e| format!("Failed to locate executable: {e}"))?;
    let canonical = fs::canonicalize(&current).unwrap_or(current);

    if let Some(parent) = canonical.parent() {
        if let Some(grandparent) = parent.parent() {
            let latest = grandparent.join("latest").join(bin_name);
            if latest.is_file() {
                return Ok(latest);
            }
        }
    }
    Ok(canonical)
}

fn ensure_bin_link(link_path: &Path, target: &Path) -> Result<(), String> {
    if let (Ok(a), Ok(b)) = (fs::canonicalize(link_path), fs::canonicalize(target)) {
        if a == b {
            return Ok(());
        }
    }
    if let Ok(existing) = fs::read_link(link_path) {
        if existing == target {
            return Ok(());
        }
    }
    if link_path.symlink_metadata().is_ok() {
        fs::remove_file(link_path)
            .map_err(|e| format!("Failed to replace {}: {e}", link_path.display()))?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link_path).map_err(|e| {
            format!(
                "Failed to symlink {} -> {}: {e}",
                link_path.display(),
                target.display()
            )
        })?;
        println!("linked: {} -> {}", link_path.display(), target.display());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_linux(home: &Path, link_path: &Path) -> Result<(), String> {
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let app_dir = data_home.join("applications");
    fs::create_dir_all(&app_dir)
        .map_err(|e| format!("Failed to create {}: {e}", app_dir.display()))?;

    let desktop_file = app_dir.join("tramp-handler.desktop");
    let desired = format!(
        "[Desktop Entry]\n\
         Name=TRAMP URL Handler\n\
         Comment=Open tramp:// URLs in Emacs (Client)\n\
         Exec={} %u\n\
         Icon=emacs\n\
         Type=Application\n\
         Terminal=false\n\
         MimeType=x-scheme-handler/tramp;\n\
         NoDisplay=true\n",
        link_path.display()
    );

    let current = fs::read_to_string(&desktop_file).ok();
    if current.as_deref() != Some(desired.as_str()) {
        fs::write(&desktop_file, &desired)
            .map_err(|e| format!("Failed to write {}: {e}", desktop_file.display()))?;
        if let Some(update_db) = find_executable_on_path("update-desktop-database") {
            let _ = Command::new(update_db).arg(&app_dir).output();
        }
        println!("installed: {}", desktop_file.display());
    }

    if let Some(xdg_mime) = find_executable_on_path("xdg-mime") {
        let config_home = env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let mimeapps = config_home.join("mimeapps.list");
        let already_set = fs::read_to_string(&mimeapps)
            .map(|text| {
                text.lines().any(|line| {
                    line == "x-scheme-handler/tramp=tramp-handler.desktop"
                        || line == "x-scheme-handler/tramp=tramp-handler.desktop;"
                })
            })
            .unwrap_or(false);
        if !already_set {
            let status = Command::new(xdg_mime)
                .args(["default", "tramp-handler.desktop", "x-scheme-handler/tramp"])
                .status()
                .map_err(|e| format!("Failed to run xdg-mime: {e}"))?;
            if !status.success() {
                return Err(format!("xdg-mime exited with status {status}"));
            }
            println!("set tramp:// handler: tramp-handler.desktop");
        }
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn install_macos(home: &Path, link_path: &Path) -> Result<(), String> {
    let app_dir = home.join("Applications");
    let app_path = app_dir.join("TRAMP URL Handler.app");
    let stamp_file = app_path.join("Contents/Resources/tramp-open.stamp");
    let desired_stamp = format!("v1:{}\n", link_path.display());

    if app_path.is_dir() && fs::read_to_string(&stamp_file).ok().as_deref() == Some(&desired_stamp)
    {
        return Ok(());
    }

    fs::create_dir_all(&app_dir)
        .map_err(|e| format!("Failed to create {}: {e}", app_dir.display()))?;

    let tmp_script =
        env::temp_dir().join(format!("tramp-handler-{}.applescript", std::process::id()));
    let escaped = link_path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let script_body = format!(
        "on open location this_URL\n\
         \x20   do shell script (quoted form of \"{escaped}\") & \" \" & (quoted form of this_URL) & \" >/dev/null 2>&1 &\"\n\
         end open location\n"
    );
    fs::write(&tmp_script, script_body)
        .map_err(|e| format!("Failed to write temporary AppleScript: {e}"))?;

    if app_path.exists() {
        let _ = fs::remove_dir_all(&app_path);
    }

    let compile_res = Command::new("osacompile")
        .arg("-o")
        .arg(&app_path)
        .arg(&tmp_script)
        .status();
    let _ = fs::remove_file(&tmp_script);

    let status = compile_res.map_err(|e| format!("Failed to run osacompile: {e}"))?;
    if !status.success() {
        return Err(format!("osacompile exited with status {status}"));
    }

    let plist = app_path.join("Contents/Info.plist");
    for cmd in [
        "Delete :CFBundleIdentifier",
        "Add :CFBundleIdentifier string org.mwolson.tramp-url-handler",
        "Delete :LSUIElement",
        "Add :LSUIElement bool true",
        "Delete :CFBundleURLTypes",
        "Add :CFBundleURLTypes array",
        "Add :CFBundleURLTypes:0 dict",
        "Add :CFBundleURLTypes:0:CFBundleURLName string TRAMP URL",
        "Add :CFBundleURLTypes:0:CFBundleURLSchemes array",
        "Add :CFBundleURLTypes:0:CFBundleURLSchemes:0 string tramp",
    ] {
        let out = Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", cmd])
            .arg(&plist)
            .output()
            .map_err(|e| format!("Failed to run PlistBuddy: {e}"))?;
        if !cmd.starts_with("Delete ") && !out.status.success() {
            return Err(format!(
                "PlistBuddy failed on {cmd:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }

    fs::write(&stamp_file, desired_stamp)
        .map_err(|e| format!("Failed to write {}: {e}", stamp_file.display()))?;

    let lsregister = Path::new("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister");
    if is_executable_file(lsregister) {
        let status = Command::new(lsregister)
            .arg("-f")
            .arg(&app_path)
            .status()
            .map_err(|e| format!("Failed to run lsregister: {e}"))?;
        if !status.success() {
            return Err(format!("lsregister exited with status {status}"));
        }
    }

    println!("installed: {}", app_path.display());
    Ok(())
}

fn format_optional_string(value: Option<&str>) -> String {
    match value {
        Some(v) => escape_elisp_string(v),
        None => "nil".to_string(),
    }
}

fn format_optional_int(value: Option<usize>) -> String {
    match value {
        Some(n) => n.to_string(),
        None => "nil".to_string(),
    }
}

fn parse_positive_int(raw: Option<&str>, name: &str) -> Result<Option<usize>, ParseError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    if s.is_empty() {
        return Ok(None);
    }
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError(format!("Invalid {name}: {:?}", s)));
    }
    let val: usize = s
        .parse()
        .map_err(|_| ParseError(format!("Invalid {name}: {:?}", s)))?;
    if val < 1 {
        return Err(ParseError(format!("Invalid {name}: {:?}", s)));
    }
    Ok(Some(val))
}

fn split_trailing_position(path: &str) -> Option<(&str, usize, Option<usize>)> {
    let (before_last, last) = path.rsplit_once(':')?;
    let last_num = parse_ascii_digits(last)?;
    if let Some((before_prev, prev)) = before_last.rsplit_once(':') {
        if let Some(prev_num) = parse_ascii_digits(prev) {
            if !before_prev.is_empty() {
                return Some((before_prev, prev_num, Some(last_num)));
            }
        }
    }
    if !before_last.is_empty() {
        return Some((before_last, last_num, None));
    }
    None
}

fn parse_ascii_digits(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn contains_control_char(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn contains_unsafe_authority(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, ':' | '|' | '/') || c.is_whitespace())
}

fn is_valid_elisp_symbol(s: &str) -> bool {
    let mut bytes = s.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn decode_utf8(raw: &str) -> Result<String, ParseError> {
    percent_decode_str(raw)
        .decode_utf8()
        .map(|s| s.into_owned())
        .map_err(|_| ParseError(format!("Invalid UTF-8 in percent-encoded value: {:?}", raw)))
}

fn decode_form_component(raw: &str) -> Result<String, ParseError> {
    let replaced = raw.replace('+', " ");
    decode_utf8(&replaced)
}

fn home_dir() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "HOME environment variable is not set".to_string())
}

fn find_executable_on_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parses_directory_url_and_builds_magit_elisp() {
        let target = parse_tramp_url(
            "tramp://ssh/mwolson@zbook26/home/mwolson/dotfiles?kind=dir",
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            target.tramp_path(),
            "/ssh:mwolson@zbook26:/home/mwolson/dotfiles"
        );
        assert_eq!(target.kind.as_deref(), Some("dir"));
        let elisp = build_elisp(&target, None).unwrap();
        assert!(elisp.contains(
            "(tramp-url-dispatch \"ssh\" \"mwolson\" \"zbook26\" \"/home/mwolson/dotfiles\" \"dir\" nil nil)"
        ));
        assert!(!elisp.contains("my-tramp-url-dispatch"));
        assert!(elisp.contains("(magit-status target)"));
        assert!(elisp.contains("(dired target)"));
        assert!(elisp.contains("\"/ssh:mwolson@zbook26:/home/mwolson/dotfiles\""));
    }

    #[test]
    fn explicit_dispatch_fn_and_validation() {
        let target = parse_tramp_url(
            "tramp://ssh/zbook26/home/mwolson/app.ts?kind=file&line=12&col=4",
            None,
            None,
        )
        .unwrap();
        let elisp = build_elisp(&target, Some("custom-tramp-dispatch")).unwrap();
        assert!(elisp.contains(
            "(custom-tramp-dispatch \"ssh\" nil \"zbook26\" \"/home/mwolson/app.ts\" \"file\" 12 4)"
        ));
        assert!(build_elisp(&target, Some("bad fn")).is_err());
    }

    #[test]
    fn resolves_dot_local_to_ssh_config_alias() {
        let tmp = TempDir::new().unwrap();
        let config_file = tmp.path().join("config");
        fs::write(
            &config_file,
            "# comment\nHost zbook26 gamelin23\n  User mwolson\nHost *.internal\n",
        )
        .unwrap();

        let aliases = read_ssh_config_aliases(Some(&config_file));
        assert_eq!(
            aliases,
            HashSet::from(["zbook26".to_string(), "gamelin23".to_string()])
        );

        let target = parse_tramp_url(
            "tramp://sshx/mwolson@zbook26.local/home/mwolson/devel/foo",
            Some(&aliases),
            None,
        )
        .unwrap();
        assert_eq!(target.host, "zbook26");
        assert_eq!(
            target.tramp_path(),
            "/sshx:mwolson@zbook26:/home/mwolson/devel/foo"
        );
    }

    #[test]
    fn parses_encoded_spaces_quotes_and_file_position() {
        let target = parse_tramp_url(
            "tramp://sshx/mwolson@zbook26/home/mwolson/my%20repo/foo%20%22bar%22.ts:42:7?kind=file",
            None,
            None,
        )
        .unwrap();
        assert_eq!(target.path, "/home/mwolson/my repo/foo \"bar\".ts");
        assert_eq!(target.line, Some(42));
        assert_eq!(target.column, Some(7));
        let elisp = build_elisp(&target, None).unwrap();
        assert!(elisp.contains(
            "(find-file \"/sshx:mwolson@zbook26:/home/mwolson/my repo/foo \\\"bar\\\".ts\")"
        ));
        assert!(elisp.contains("(forward-line 41)"));
        assert!(elisp.contains("(move-to-column 6)"));
    }

    #[test]
    fn parses_query_line_and_col() {
        let target = parse_tramp_url(
            "tramp://ssh/maxstudio26/Users/mwolson/src/app.ts?kind=file&line=10&col=3",
            None,
            None,
        )
        .unwrap();
        assert_eq!(target.username, None);
        assert_eq!(
            target.tramp_path(),
            "/ssh:maxstudio26:/Users/mwolson/src/app.ts"
        );
        assert_eq!(target.line, Some(10));
        assert_eq!(target.column, Some(3));
    }

    #[test]
    fn accepts_rpc_method() {
        let target = parse_tramp_url(
            "tramp://rpc/mwolson@nanashi/home/mwolson/dotfiles?kind=dir",
            None,
            None,
        )
        .unwrap();
        assert_eq!(target.method, "rpc");
        assert_eq!(
            target.tramp_path(),
            "/rpc:mwolson@nanashi:/home/mwolson/dotfiles"
        );
    }

    #[test]
    fn rejects_unsafe_urls() {
        let bad_urls = [
            "http://sshx/zbook26/tmp",
            "tramp://sudo/root@zbook26/etc",
            "tramp://sshx/mwolson:secret@zbook26/tmp",
            "tramp://sshx/zbook26:2222/tmp",
            "tramp://sshx/zbook26|sudo:root@zbook26/etc",
            "tramp://sshx/zbook26",
            "tramp://sshx/zbook26/tmp\n(kill-emacs)",
            "tramp://sshx/zbook26/tmp?kind=eval",
        ];
        for url in bad_urls {
            assert!(
                parse_tramp_url(url, None, None).is_err(),
                "expected error for URL: {url}"
            );
        }
    }

    #[test]
    fn builds_emacsclient_command() {
        let target = parse_tramp_url(
            "tramp://sshx/zbook26/home/mwolson/repo?kind=dir",
            None,
            None,
        )
        .unwrap();
        let cmd =
            build_emacsclient_command(&target, Path::new("/usr/bin/emacsclient"), None).unwrap();
        assert_eq!(
            &cmd[..5],
            &[
                "/usr/bin/emacsclient",
                "--alternate-editor=",
                "--reuse-frame",
                "-n",
                "--eval",
            ]
        );
    }
}
