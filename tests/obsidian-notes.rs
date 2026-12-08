use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A fresh empty folder under the temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "obsidian-notes-rust-{prefix}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn str(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the binary with an isolated home (no saved default vault unless the
/// test saves one) and no OBSIDIAN_VAULT.
fn run(home: &TempDir, args: &[&str], stdin: &str, env: &[(&str, &str)]) -> (i32, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_obsidian-notes"));
    cmd.args(args)
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env_remove("OBSIDIAN_VAULT")
        .env("COLUMNS", "80")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn note_path(vault: &TempDir, project: &str, slug: &str) -> PathBuf {
    let date = today();
    vault
        .path()
        .join("Claude Notes")
        .join(project)
        .join(format!("{date}-{slug}.md"))
}

/// Today's UTC date, from a file the binary just wrote (avoids a date crate).
fn today() -> String {
    let home = TempDir::new("date");
    let vault = TempDir::new("date-vault");
    run(
        &home,
        &[
            "note:create",
            "--project=p",
            "--title=t",
            &format!("--vault={}", vault.str()),
        ],
        "",
        &[],
    );
    let dir = vault.path().join("Claude Notes").join("p");
    let name = std::fs::read_dir(dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    name.to_string_lossy()[..10].to_string()
}

fn global_config(home: &TempDir) -> Option<String> {
    std::fs::read_to_string(home.path().join(".obsidian-notes-cli/config.json")).ok()
}

#[test]
fn writes_a_note_with_frontmatter_into_the_vault() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let (code, out) = run(
        &home,
        &[
            "note:create",
            "--project",
            "my-project",
            "--title=Decision: use SQLite",
            "--tags=architecture",
            "--tags=decision",
            &format!("--vault={}", vault.str()),
        ],
        "  We chose SQLite.\n\n",
        &[],
    );
    assert_eq!(code, 0, "{out}");

    let path = note_path(&vault, "my-project", "decision-use-sqlite");
    let content = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines[0], "---");
    assert_eq!(lines[1], "source: claude-code");
    assert_eq!(lines[2], "tags: [architecture, decision]");
    assert_eq!(lines[3], "project: my-project");
    assert_eq!(lines[4], "title: Decision: use SQLite");
    assert!(lines[5].starts_with("created: ") && lines[5].ends_with("+00:00"));
    assert!(lines[6].starts_with("updated: "));
    assert!(content.ends_with("---\n\nWe chose SQLite.\n"), "{content}");

    let shown = format!(
        "  INFO  Note written to {}{}Claude Notes{}my-project{}",
        vault.str(),
        std::path::MAIN_SEPARATOR,
        std::path::MAIN_SEPARATOR,
        std::path::MAIN_SEPARATOR
    );
    assert!(out.contains(&shown), "{out}");
}

#[test]
fn keeps_created_when_rewriting_and_notifies_the_bridge() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let mut server = mockito::Server::new();
    let port = server
        .host_with_port()
        .rsplit(':')
        .next()
        .unwrap()
        .to_string();
    std::fs::write(
        vault.path().join(".claude-notes.json"),
        format!(
            r#"{{"folderPattern":"Notes/{{project}}/{{slug}}.md","frontmatterDefaults":{{"source":"claude-code","tags":["ai"]}},"bridgePort":{port}}}"#
        ),
    )
    .unwrap();
    let bridge = server
        .mock("POST", "/notes")
        .match_body(mockito::Matcher::PartialJsonString(
            r#"{"content":"Second","frontmatter":{"title":"Same","tags":["ai","x"]}}"#.into(),
        ))
        .create();

    let path = vault.path().join("Notes").join("app").join("same.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "---\nsource: claude-code\ncreated: 2020-01-01T00:00:00+00:00\n---\n\nFirst\n",
    )
    .unwrap();

    let vault_arg = format!("--vault={}", vault.str());
    let args = [
        "note:create",
        "--project=App",
        "--title=Same",
        "--tags=x",
        "--tags=ai",
        &vault_arg,
    ];
    let (code, out) = run(&home, &args, "Second", &[]);
    assert_eq!(code, 0, "{out}");
    bridge.assert();

    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("\ntags: [ai, x]\n"), "{content}");
    assert!(
        content.contains("\ncreated: 2020-01-01T00:00:00+00:00\n"),
        "{content}"
    );
}

#[test]
fn requires_project_and_title() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let (code, out) = run(
        &home,
        &["note:create", &format!("--vault={}", vault.str())],
        "",
        &[],
    );
    assert_eq!(code, 1);
    assert!(
        out.contains("  ERROR  Both --project and --title are required."),
        "{out}"
    );
}

#[test]
fn fails_for_a_vault_that_does_not_exist_or_is_missing() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let missing = vault.path().join("does-not-exist");
    let (code, out) = run(
        &home,
        &[
            "note:create",
            "--project=x",
            "--title=y",
            &format!("--vault={}", missing.display()),
        ],
        "",
        &[],
    );
    assert_eq!(code, 1);
    assert!(out.contains("Vault path does not exist: "), "{out}");

    let (code, out) = run(&home, &["note:create", "--project=x", "--title=y"], "", &[]);
    assert_eq!(code, 1);
    assert!(
        out.contains("No vault path given. Pass --vault or set OBSIDIAN_VAULT."),
        "{out}"
    );
}

#[test]
fn falls_back_to_obsidian_vault_then_the_saved_default() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let args = ["note:create", "--project=env", "--title=Env note"];
    let (code, out) = run(&home, &args, "", &[("OBSIDIAN_VAULT", &vault.str())]);
    assert_eq!(code, 0, "{out}");
    assert!(note_path(&vault, "env", "env-note").is_file());

    let other = TempDir::new("vault");
    run(&home, &["vault:config", &other.str()], "", &[]);
    let (code, out) = run(&home, &args, "", &[]);
    assert_eq!(code, 0, "{out}");
    assert!(note_path(&other, "env", "env-note").is_file());
}

#[test]
fn prints_the_note_body_without_frontmatter() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let path = vault.path().join("note.md");
    std::fs::write(
        &path,
        "---\nsource: claude-code\ntitle: Decision: use SQLite\n---\n\nThe actual body.\n",
    )
    .unwrap();
    let (code, out) = run(&home, &["note:read", &path.to_string_lossy()], "", &[]);
    assert_eq!(code, 0);
    assert_eq!(out, "The actual body.");

    let missing = vault.path().join("missing.md");
    let (code, out) = run(&home, &["note:read", &missing.to_string_lossy()], "", &[]);
    assert_eq!(code, 1);
    assert!(out.contains("Note not found: "), "{out}");
}

#[test]
fn lists_claude_code_notes() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let vault_arg = format!("--vault={}", vault.str());

    let (code, out) = run(&home, &["note:list", &vault_arg], "", &[]);
    assert_eq!(code, 0);
    assert!(out.contains("  WARN  No Claude Code notes found."), "{out}");

    std::fs::create_dir_all(vault.path().join("a")).unwrap();
    std::fs::create_dir_all(vault.path().join(".trash")).unwrap();
    let note = |p: &str, fm: &str| {
        std::fs::write(vault.path().join(p), format!("---\n{fm}\n---\n\nx\n")).unwrap()
    };
    note(
        "a/one.md",
        "source: claude-code\nproject: alpha\ntitle: First?",
    );
    note("two.md", "source: claude-code\nproject: beta");
    note("mine.md", "source: me\nproject: alpha\ntitle: Mine");
    note(
        ".trash/old.md",
        "source: claude-code\nproject: alpha\ntitle: Old",
    );

    let line = |first: &str, second: &str| {
        let dots = 76 - first.len() - second.len() - 2;
        format!("  {first} {} {second}\n", ".".repeat(dots))
    };
    let (code, out) = run(&home, &["note:list", &vault_arg], "", &[]);
    assert_eq!(code, 0);
    assert_eq!(out, line("First", "alpha") + &line("two", "beta"));

    let (_, out) = run(&home, &["note:list", "--project=beta", &vault_arg], "", &[]);
    assert_eq!(out, line("two", "beta"));

    let (code, out) = run(&home, &["note:list"], "", &[]);
    assert_eq!(code, 1);
    assert!(
        out.contains("Vault path missing or does not exist."),
        "{out}"
    );
}

#[test]
fn shows_saves_and_validates_the_default_vault() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");

    let (code, out) = run(&home, &["vault:config"], "", &[]);
    assert_eq!(code, 0);
    assert!(
        out.contains("  WARN  No default vault configured. Run: vault:config <path>."),
        "{out}"
    );

    let (code, out) = run(
        &home,
        &["vault:config", &format!("{}/", vault.str())],
        "",
        &[],
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(&format!("Default vault saved: {}.", vault.str())));
    let expected = serde_json::to_string(&vault.str()).unwrap();
    assert_eq!(
        global_config(&home).unwrap(),
        format!("{{\n    \"vault\": {expected}\n}}\n")
    );

    let (_, out) = run(&home, &["vault:config"], "", &[]);
    assert!(out.contains(&format!("  INFO  Default vault: {}.", vault.str())));

    let missing = home.path().join("does-not-exist");
    let (code, _) = run(
        &home,
        &["vault:config", &missing.to_string_lossy()],
        "",
        &[],
    );
    assert_eq!(code, 1);
}

#[test]
fn initializes_a_vault() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let (code, out) = run(&home, &["vault:init", &vault.str()], "", &[]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(&format!("Vault initialized at {}.", vault.str())));
    assert!(vault.path().join("Claude Notes").is_dir());
    assert_eq!(
        std::fs::read_to_string(vault.path().join(".claude-notes.json")).unwrap(),
        "{\n    \"folderPattern\": \"Claude Notes/{project}/{date}-{slug}.md\",\n    \"frontmatterDefaults\": {\n        \"source\": \"claude-code\",\n        \"tags\": []\n    },\n    \"bridgePort\": 27124\n}\n"
    );
    assert!(global_config(&home).unwrap().contains("\"vault\""));
}

#[test]
fn init_respects_no_default_and_an_existing_config() {
    let home = TempDir::new("home");
    let vault = TempDir::new("vault");
    let (code, _) = run(
        &home,
        &["vault:init", &vault.str(), "--no-default"],
        "",
        &[],
    );
    assert_eq!(code, 0);
    assert!(global_config(&home).is_none());

    std::fs::write(vault.path().join(".claude-notes.json"), "{}").unwrap();
    let (code, out) = run(&home, &["vault:init", &vault.str()], "", &[]);
    assert_eq!(code, 0);
    assert!(out.contains(".claude-notes.json already exists, leaving it untouched."));
    assert_eq!(
        std::fs::read_to_string(vault.path().join(".claude-notes.json")).unwrap(),
        "{}"
    );
    assert!(global_config(&home).is_some());

    let (code, _) = run(
        &home,
        &["vault:init", &home.path().join("nope").to_string_lossy()],
        "",
        &[],
    );
    assert_eq!(code, 1);
}
