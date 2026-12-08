//! Vault config, frontmatter, note writing and the bridge call: the PHP
//! version's NoteConfig, FrontmatterParser, NoteWriterService, BridgeClient
//! and GlobalConfig, with the same files, formats and fallbacks.

use serde::Serialize;
use serde_json::{Map, Value, json};
use std::path::{MAIN_SEPARATOR_STR, Path};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_FOLDER_PATTERN: &str = "Claude Notes/{project}/{date}-{slug}.md";
pub const DEFAULT_BRIDGE_PORT: u16 = 27124;
pub const CONFIG_FILE: &str = ".claude-notes.json";

pub fn default_frontmatter() -> Map<String, Value> {
    let Value::Object(map) = json!({"source": "claude-code", "tags": []}) else {
        unreachable!()
    };
    map
}

/// PHP's `trim()`/`rtrim()` character set.
const PHP_WS: &[char] = &[' ', '\t', '\n', '\r', '\0', '\x0B'];

pub fn php_trim(s: &str) -> &str {
    s.trim_matches(PHP_WS)
}

/// `rtrim($path, '/\\')`.
pub fn trim_slashes(s: &str) -> &str {
    s.trim_end_matches(['/', '\\'])
}

pub struct NoteConfig {
    pub vault_path: String,
    pub folder_pattern: String,
    pub frontmatter_defaults: Map<String, Value>,
    pub bridge_port: u16,
}

impl NoteConfig {
    /// Defaults, overridden key by key by the vault's own `.claude-notes.json`.
    pub fn for_vault(vault: &str) -> Self {
        let vault_path = trim_slashes(vault).to_string();
        let overrides = std::fs::read(format!("{vault_path}/{CONFIG_FILE}"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let get = |key: &str| overrides.get(key).filter(|v| !v.is_null());

        Self {
            folder_pattern: get("folderPattern")
                .map(php_string)
                .unwrap_or_else(|| DEFAULT_FOLDER_PATTERN.into()),
            frontmatter_defaults: match get("frontmatterDefaults") {
                Some(Value::Object(m)) => m.clone(),
                Some(Value::Array(_)) => Map::new(),
                _ => default_frontmatter(),
            },
            bridge_port: get("bridgePort")
                .and_then(|v| php_string(v).trim().parse().ok())
                .unwrap_or(DEFAULT_BRIDGE_PORT),
            vault_path,
        }
    }
}

/// `"{$value}"` in PHP: true is "1", false and null are "", arrays are "Array".
pub fn php_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "1".into(),
        Value::Bool(false) | Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        Value::Array(_) | Value::Object(_) => "Array".into(),
    }
}

fn values(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => vec![],
    }
}

/// The flat `key: value` block this CLI writes. Not a YAML parser: like the PHP
/// version it needs the file to start with `---\n` and stops at the first `\n---`.
pub fn parse_frontmatter(content: &str) -> Vec<(String, String)> {
    let Some(rest) = content.strip_prefix("---\n") else {
        return vec![];
    };
    let Some(end) = rest.find("\n---") else {
        return vec![];
    };
    let mut out: Vec<(String, String)> = vec![];
    for line in rest[..end].split('\n') {
        if let Some((key, value)) = line.split_once(':') {
            let key = php_trim(key).to_string();
            let value = php_trim(value).to_string();
            match out.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 = value,
                None => out.push((key, value)),
            }
        }
    }
    out
}

pub fn frontmatter_get<'a>(fm: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fm.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The note body: the frontmatter block (and one blank line) removed, trailing
/// whitespace trimmed.
pub fn strip_body(content: &str) -> &str {
    let body = content
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---\n").map(|i| &rest[i + 5..]))
        .map(|b| b.strip_prefix('\n').unwrap_or(b))
        .unwrap_or(content);
    body.trim_end_matches(PHP_WS)
}

/// Laravel's `Str::slug()`: ASCII, lower case, `@` as `at`, runs of
/// separators and whitespace as one `-`, everything else dropped.
pub fn slug(title: &str) -> String {
    let ascii = deunicode::deunicode(title)
        .replace('_', "-")
        .replace('@', "-at-")
        .to_lowercase();
    let mut out = String::new();
    for c in ascii.chars() {
        if c == '-' || c.is_whitespace() {
            if !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        } else if c.is_alphanumeric() {
            out.push(c);
        }
    }
    out.trim_end_matches('-').to_string()
}

/// `(YYYY-MM-DD, YYYY-MM-DDTHH:MM:SS+00:00)` for now, in UTC like the PHP app.
pub fn now() -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    stamp(secs)
}

fn stamp(secs: i64) -> (String, String) {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let date = format!("{y:04}-{m:02}-{d:02}");
    let iso = format!(
        "{date}T{:02}:{:02}:{:02}+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    );
    (date, iso)
}

pub struct Written {
    pub path: String,
    pub frontmatter: Map<String, Value>,
}

pub fn write_note(
    config: &NoteConfig,
    project: &str,
    title: &str,
    tags: &[String],
    body: &str,
) -> std::io::Result<Written> {
    let (date, iso) = now();
    let relative = config
        .folder_pattern
        .replace("{project}", &slug(project))
        .replace("{date}", &date)
        .replace("{slug}", &slug(title));
    let path = format!(
        "{}{MAIN_SEPARATOR_STR}{}",
        config.vault_path,
        relative.replace('/', MAIN_SEPARATOR_STR)
    );

    let created = std::fs::read(&path)
        .ok()
        .and_then(|b| {
            frontmatter_get(&parse_frontmatter(&String::from_utf8_lossy(&b)), "created")
                .map(str::to_string)
        })
        .unwrap_or_else(|| iso.clone());

    // array_unique: first occurrence wins, compared as strings.
    let mut all_tags: Vec<Value> = vec![];
    let default_tags = config.frontmatter_defaults.get("tags").map(values);
    for tag in default_tags
        .unwrap_or_default()
        .into_iter()
        .cloned()
        .chain(tags.iter().map(|t| Value::String(t.clone())))
    {
        if !all_tags.iter().any(|t| php_string(t) == php_string(&tag)) {
            all_tags.push(tag);
        }
    }

    let mut frontmatter = config.frontmatter_defaults.clone();
    frontmatter.insert("project".into(), project.into());
    frontmatter.insert("title".into(), title.into());
    frontmatter.insert("tags".into(), Value::Array(all_tags));
    frontmatter.insert("created".into(), created.into());
    frontmatter.insert("updated".into(), iso.into());

    if let Some(dir) = Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, render(&frontmatter, body))?;
    Ok(Written { path, frontmatter })
}

fn render(frontmatter: &Map<String, Value>, body: &str) -> String {
    let mut lines = vec!["---".to_string()];
    for (key, value) in frontmatter {
        lines.push(match value {
            Value::Array(_) | Value::Object(_) => format!(
                "{key}: [{}]",
                values(value)
                    .into_iter()
                    .map(php_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ => format!("{key}: {}", php_string(value)),
        });
    }
    lines.extend(["---".into(), String::new(), body.into()]);
    lines.join("\n") + "\n"
}

/// Best-effort push to the Obsidian plugin's local bridge so its sidebar
/// refreshes at once. The file on disk is the source of truth, so any failure
/// (bridge off, Obsidian closed) is ignored.
pub fn notify_bridge(config: &NoteConfig, written: &Written, body: &str) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(1)))
        .timeout_connect(Some(Duration::from_millis(500)))
        .http_status_as_error(false)
        .build()
        .into();
    let payload = json!({
        "path": written.path,
        "frontmatter": written.frontmatter,
        "content": body,
    });
    let _ = agent
        .post(format!("http://127.0.0.1:{}/notes", config.bridge_port))
        .header("Content-Type", "application/json")
        .send(payload.to_string());
}

/// `~/.obsidian-notes-cli/config.json`, home being `HOME`, else `USERPROFILE`.
pub fn global_config_path() -> String {
    let home = std::env::var("HOME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var("USERPROFILE").ok())
        .unwrap_or_default();
    format!("{}/.obsidian-notes-cli/config.json", trim_slashes(&home))
}

pub fn global_vault() -> Option<String> {
    let data: Value = serde_json::from_slice(&std::fs::read(global_config_path()).ok()?).ok()?;
    data.get("vault")
        .filter(|v| !v.is_null())
        .map(php_string)
        .filter(|v| !v.is_empty())
}

pub fn set_global_vault(vault: &str) -> std::io::Result<()> {
    let file = global_config_path();
    if let Some(dir) = Path::new(&file).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&file, php_json(&json!({ "vault": vault })))
}

/// `json_encode($v, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)."\n"`:
/// four-space indent, non-ASCII as `\uXXXX`.
pub fn php_json(value: &Value) -> String {
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(
        &mut buf,
        serde_json::ser::PrettyFormatter::with_indent(b"    "),
    );
    value
        .serialize(&mut ser)
        .expect("JSON values always serialize");
    let mut out = String::new();
    for c in String::from_utf8_lossy(&buf).chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_like_laravel() {
        assert_eq!(slug("Decision: use SQLite"), "decision-use-sqlite");
        assert_eq!(slug("my_project"), "my-project");
        assert_eq!(slug("  Ação -- rápida  "), "acao-rapida");
        assert_eq!(slug("mail@host"), "mail-at-host");
        assert_eq!(slug("C++ & Rust!"), "c-rust");
    }

    #[test]
    fn formats_utc_dates() {
        assert_eq!(
            stamp(0),
            ("1970-01-01".into(), "1970-01-01T00:00:00+00:00".into())
        );
        assert_eq!(
            stamp(1_772_323_199),
            ("2026-02-28".into(), "2026-02-28T23:59:59+00:00".into())
        );
        assert_eq!(stamp(951_782_400).0, "2000-02-29");
    }

    #[test]
    fn parses_frontmatter() {
        let fm = parse_frontmatter("---\nsource: claude-code\ntitle: A: b\n---\n\nbody\n");
        assert_eq!(frontmatter_get(&fm, "source"), Some("claude-code"));
        assert_eq!(frontmatter_get(&fm, "title"), Some("A: b"));
        assert!(parse_frontmatter("no frontmatter").is_empty());
        assert!(parse_frontmatter("---\n---\n").is_empty());
        assert_eq!(parse_frontmatter("---\n\n---").len(), 0);
    }

    #[test]
    fn strips_the_frontmatter_block() {
        assert_eq!(strip_body("---\na: b\n---\n\nThe body.\n\n"), "The body.");
        assert_eq!(strip_body("---\na: b\n---\nNo gap"), "No gap");
        assert_eq!(strip_body("plain\n"), "plain");
    }

    #[test]
    fn renders_like_php() {
        let mut fm = default_frontmatter();
        fm.insert("tags".into(), json!(["a", "b"]));
        fm.insert("flag".into(), json!(true));
        assert_eq!(
            render(&fm, "Body"),
            "---\nsource: claude-code\ntags: [a, b]\nflag: 1\n---\n\nBody\n"
        );
    }

    #[test]
    fn encodes_json_like_php() {
        assert_eq!(
            php_json(&json!({"vault": "C:\\Vaults/é", "tags": []})),
            "{\n    \"vault\": \"C:\\\\Vaults/\\u00e9\",\n    \"tags\": []\n}\n"
        );
    }
}
