//! Exercise the real CLI and Git transport in an isolated home.
#![cfg(unix)]
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

struct Fixture {
    tmp: tempfile::TempDir,
}
impl Fixture {
    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }
    fn write(&self, path: &str, data: &str) {
        let p = self.path(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }
    fn script(&self, name: &str, body: &str) {
        self.write(name, &format!("#!/bin/sh\n{body}\n"));
        fs::set_permissions(self.path(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn cmd(&self, bin: &str) -> Command {
        let mut c = Command::new(bin);
        c.current_dir(self.tmp.path())
            .env("HOME", self.tmp.path())
            .env("XDG_CONFIG_HOME", self.path(".config"))
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.tmp.path().display()),
            )
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.org")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.org")
            .env("GIT_CONFIG_COUNT", "1")
            .env(
                "GIT_CONFIG_KEY_0",
                format!("url.{}.insteadOf", self.path("remote.git").display()),
            )
            .env("GIT_CONFIG_VALUE_0", "https://github.com/test/demo.git");
        c
    }
    fn call(&self, bin: &str, args: &[&str], code: i32) -> String {
        let out = self.cmd(bin).args(args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "{args:?} {} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }
    fn cli(&self, args: &[&str]) -> String {
        self.call(env!("CARGO_BIN_EXE_ostrata"), args, 0)
    }
    fn git(&self, args: &[&str]) -> String {
        self.call("git", args, 0)
    }
    fn new() -> Self {
        let s = Self {
            tmp: tempfile::tempdir().unwrap(),
        };
        s.script("gh", "test \"$1\" = auth");
        s.script("notify-send", r#"echo "$*" >> "$HOME/notifications""#);
        s.script("systemctl", r#"echo "$*" >> "$HOME/timer""#);
        s.git(&["init", "-b", "main", "src"]);
        s.write("src/assets/skills/demo/SKILL.md", "original");
        s.write("src/assets/skills/other/SKILL.md", "other");
        s.write(
            "src/assets/skills/ostrata.json",
            r#"{"version":1,"skills":{"demo":{"tags":["team"]},"other":{"tags":["local"]}}}"#,
        );
        s.git(&["-C", "src", "add", "."]);
        s.git(&["-C", "src", "commit", "-m", "init"]);
        s.git(&["clone", "--bare", "src", "remote.git"]);
        s.cli(&[
            "configure",
            "test/demo",
            "--directory",
            "assets/skills",
            "--tags",
            "team,work",
        ]);
        s
    }
    fn publish(&self) {
        self.publish_text("remote edit")
    }
    fn publish_text(&self, text: &str) {
        self.git(&["-C", "src", "pull", "-q", "../remote.git", "main"]);
        self.write("src/assets/skills/demo/SKILL.md", text);
        self.git(&["-C", "src", "commit", "-am", "update"]);
        self.git(&["-C", "src", "push", "../remote.git", "main"]);
    }
    fn remote(&self, path: &str) -> String {
        self.git(&[
            "--git-dir=remote.git",
            "show",
            &format!("main:assets/skills/{path}"),
        ])
    }
    fn tags(&self, name: &str) -> Vec<String> {
        let manifest: serde_json::Value =
            serde_json::from_str(&self.remote("ostrata.json")).unwrap();
        serde_json::from_value(manifest["skills"][name]["tags"].clone()).unwrap_or_default()
    }
    fn tree(&self) -> String {
        self.git(&[
            "--git-dir=remote.git",
            "ls-tree",
            "-r",
            "--name-only",
            "main",
        ])
    }
}
const DEMO: &str = ".codex/skills/demo/SKILL.md";
#[test]
fn preview_and_change_notifications() {
    let f = Fixture::new();
    assert!(f.cli(&["sync", "--dry-run"]).contains("↓ demo"));
    assert!(!f.path(DEMO).exists());
    f.cli(&["sync", "--background"]);
    assert!(!f.path(".codex/skills/other").exists());
    assert!(f.path(".claude/skills/demo").is_symlink());
    f.cli(&["sync", "--background"]);
    assert_eq!(
        fs::read_to_string(f.path("notifications"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    f.write(DEMO, "edit");
    f.cli(&["sync", "--background"]);
    assert_eq!(f.remote("demo/SKILL.md"), "edit");
    assert_eq!(
        fs::read_to_string(f.path("notifications"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}
#[test]
fn conflict_preserves_both() {
    let f = Fixture::new();
    f.cli(&["sync"]);
    f.cli(&["tag", "demo", "work"]);
    f.cli(&["sync"]);
    f.write(DEMO, "local edit");
    f.publish();
    f.cli(&["tag", "demo", "work"]);
    let output = f.call(env!("CARGO_BIN_EXE_ostrata"), &["sync"], 2);
    assert!(
        output.contains("-local edit") && output.contains("+remote edit"),
        "{output}"
    );
    assert_eq!(f.remote("demo/SKILL.md"), "remote edit");
    assert_eq!(fs::read_to_string(f.path(DEMO)).unwrap(), "local edit");
    // The untag waits for the conflict instead of getting lost.
    f.publish_text("local edit");
    f.cli(&["sync"]);
    assert_eq!(f.tags("demo"), ["team"]);
}
#[test]
fn tags_and_disabled_state() {
    let f = Fixture::new();
    f.cli(&["sync"]);
    f.cli(&["toggle", "demo"]);
    assert!(!f.path(DEMO).exists());
    f.publish();
    f.cli(&["sync"]);
    assert!(!f.path(DEMO).exists());
    f.cli(&["tag", "demo", "work"]);
    f.cli(&["sync"]);
    // Another tag adds a label, not a second copy.
    assert_eq!(f.tags("demo"), ["team", "work"]);
    assert_eq!(f.tree().matches("SKILL.md").count(), 2);
    f.cli(&["tag", "demo", "team"]);
    f.cli(&["sync"]);
    assert_eq!(f.tags("demo"), ["work"]);
    assert_eq!(f.remote("demo/SKILL.md"), "remote edit");
    f.cli(&["tag", "demo", "work"]);
    f.cli(&["sync"]);
    assert!(!f.tree().contains("demo") && f.tree().contains("other"));
    assert!(f.cli(&["sync"]).contains("Up to date"));
    f.cli(&["toggle", "demo"]);
    assert!(f.path(DEMO).exists());
}
#[test]
fn rename_replaces_the_remote_folder() {
    let f = Fixture::new();
    f.cli(&["sync"]);
    f.cli(&["rename", "demo", "better"]);
    f.cli(&["sync"]);
    assert_eq!(f.remote("better/SKILL.md"), "original");
    assert_eq!(f.tags("better"), ["team"]);
    assert!(!f.tree().contains("demo"));
    assert!(f.path(".claude/skills/better").is_symlink());
    assert!(!f.path(".codex/skills/demo").exists());
}
#[test]
fn remote_changes_survive_untagging_and_removal_is_respected() {
    let f = Fixture::new();
    f.cli(&["sync"]);
    f.publish();
    f.cli(&["tag", "demo", "team"]);
    let output = f.call(env!("CARGO_BIN_EXE_ostrata"), &["sync"], 2);
    assert!(output.contains("changed on GitHub"), "{output}");
    assert_eq!(f.tags("demo"), ["team"]);
    assert_eq!(fs::read_to_string(f.path(DEMO)).unwrap(), "remote edit");
    // Removed on another computer: the local files stay but are not uploaded again.
    f.git(&["-C", "src", "rm", "-qr", "assets/skills/demo"]);
    f.write("src/assets/skills/ostrata.json", r#"{"version":1}"#);
    f.git(&["-C", "src", "commit", "-am", "remove"]);
    f.git(&["-C", "src", "push", "../remote.git", "main"]);
    assert!(f.cli(&["sync"]).contains("Up to date"));
    assert!(f.path(DEMO).exists() && !f.tree().contains("demo"));
}
#[test]
fn unselected_tags_stay_local_and_default_folder_is_skills() {
    let f = Fixture::new();
    f.cli(&[
        "configure",
        "test/demo",
        "--directory",
        "",
        "--tags",
        "work",
    ]);
    for (name, tag) in [("review", "work"), ("secret", "private")] {
        f.cli(&["create", name]);
        f.cli(&["tag", name, tag]);
    }
    f.cli(&["sync"]);
    let tree = f.tree();
    assert!(tree.contains("\nskills/ostrata.json\nskills/review/SKILL.md"));
    assert!(!tree.contains("secret"));
    f.write("src/assets/skills/ostrata.json", r#"{"version":2}"#);
    f.git(&["-C", "src", "pull", "-q", "../remote.git", "main"]);
    f.git(&["-C", "src", "commit", "-am", "newer"]);
    f.git(&["-C", "src", "push", "../remote.git", "main"]);
    f.cli(&[
        "configure",
        "test/demo",
        "--directory",
        "assets/skills",
        "--tags",
        "work",
    ]);
    assert!(
        f.call(env!("CARGO_BIN_EXE_ostrata"), &["sync"], 1)
            .contains("Update Ostrata")
    );
}
#[test]
fn links_preserve_sources() {
    let f = Fixture::new();
    f.write(".codex/AGENTS.md", "rules");
    f.cli(&["link", "@prompt", "Codex", "Claude"]);
    assert_eq!(
        fs::read_to_string(f.path(".claude/CLAUDE.md")).unwrap(),
        "rules"
    );
    f.cli(&["unlink", "@prompt", "Claude"]);
    assert!(f.path(".codex/AGENTS.md").exists());
    f.cli(&["create", "review"]);
    f.cli(&["link", "review", "Codex", "Pi"]);
    assert!(f.path(".pi/agent/skills/review").is_symlink());
    f.cli(&["unlink", "review", "Pi"]);
    assert!(f.path(".codex/skills/review/SKILL.md").exists());
}
#[test]
fn merge_replaces_copies_with_links() {
    let f = Fixture::new();
    f.write(".codex/skills/review/SKILL.md", "codex");
    f.write(".claude/skills/review/SKILL.md", "claude");
    let output = f.call(env!("CARGO_BIN_EXE_ostrata"), &["merge", "review"], 1);
    assert!(output.contains("-codex") && output.contains("+claude"));
    assert!(!f.path(".claude/skills/review").is_symlink());
    f.cli(&["merge", "review", "Claude"]);
    assert!(f.path(".codex/skills/review").is_symlink());
    assert_eq!(
        fs::read_to_string(f.path(".codex/skills/review/SKILL.md")).unwrap(),
        "claude"
    );
    assert_eq!(fs::read_dir(f.path(".ostrata/backups")).unwrap().count(), 1);
    f.cli(&["move", "review", "Codex"]);
    assert!(!f.path(".codex/skills/review").is_symlink());
    assert!(f.path(".claude/skills/review").is_symlink());
}
#[test]
fn main_harness_and_pasted_links() {
    let f = Fixture::new();
    f.cli(&["main", "Claude"]);
    f.cli(&[
        "configure",
        "https://github.com/test/demo/tree/main",
        "--directory",
        "assets/skills",
        "--tags",
        "team",
    ]);
    f.cli(&["sync"]);
    assert!(!f.path(".claude/skills/demo").is_symlink());
    assert!(f.path(".codex/skills/demo").is_symlink());
}
#[test]
fn reject_links_and_bad_names() {
    let f = Fixture::new();
    f.call(env!("CARGO_BIN_EXE_ostrata"), &["create", "../escape"], 1);
    f.cli(&["sync"]);
    std::os::unix::fs::symlink(Path::new("/"), f.path(".codex/skills/demo/nested")).unwrap();
    assert!(
        f.call(env!("CARGO_BIN_EXE_ostrata"), &["sync"], 1)
            .contains("nested link")
    );
}
#[test]
fn gh_required() {
    let f = Fixture::new();
    f.script("gh", "exit 1");
    assert!(
        f.call(env!("CARGO_BIN_EXE_ostrata"), &["sync"], 1)
            .contains("gh auth login")
    );
}
#[cfg(target_os = "linux")]
#[test]
fn timer_defaults_to_twice_daily() {
    let f = Fixture::new();
    f.cli(&["schedule"]);
    let timer = f.path(".config/systemd/user/ostrata.timer");
    assert!(fs::read_to_string(&timer).unwrap().contains("720min"));
    f.cli(&["schedule", "off"]);
    assert!(!timer.exists());
}

#[test]
fn first_sync_never_uses_file_dates() {
    let f = Fixture::new();
    f.write(DEMO, "different");
    fs::File::open(f.path(DEMO))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    for flag in ["--dry-run", "--background"] {
        assert!(
            f.call(env!("CARGO_BIN_EXE_ostrata"), &["sync", flag], 2)
                .contains("Conflict: demo")
        );
        assert_eq!(fs::read_to_string(f.path(DEMO)).unwrap(), "different");
        assert_eq!(f.remote("demo/SKILL.md"), "original");
    }
}
#[test]
fn onboard_existing_skill_and_back_up_before_pull() {
    let f = Fixture::new();
    let path = ".claude/skills/demo/SKILL.md";
    f.write(path, "original");
    f.write(".codex/skills/mine/SKILL.md", "local");
    let preview = f.cli(&["sync", "--dry-run"]);
    assert!(
        preview.contains("1 identical") && preview.contains("1 local only"),
        "{preview}"
    );
    f.cli(&["sync"]);
    assert!(!f.path(DEMO).exists());
    f.publish();
    f.cli(&["sync"]);
    assert_eq!(fs::read_to_string(f.path(path)).unwrap(), "remote edit");
    let backup = fs::read_dir(f.path(".ostrata/backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        fs::read_to_string(backup.join("demo/SKILL.md")).unwrap(),
        "original"
    );
    assert!(!f.tree().contains("mine"));
}

#[test]
fn sync_links_only_selected_agents() {
    let f = Fixture::new();
    let path = f.path(".ostrata/config.json");
    let mut config: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    config["link_targets"] = serde_json::json!(["Pi", "Claude"]);
    fs::write(path, serde_json::to_vec(&config).unwrap()).unwrap();
    f.cli(&["sync"]);
    for folder in [".pi/agent/skills/demo", ".claude/skills/demo"] {
        assert!(f.path(folder).is_symlink());
    }
    assert!(!f.path(".agents/skills/demo").exists());
}
