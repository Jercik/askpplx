use std::fs;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::{fs::PermissionsExt, net::UnixStream};
use std::path::PathBuf;
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

struct Home(TempDir);

impl Home {
    fn new() -> Self {
        Self(tempdir().unwrap())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_askpplx"));
        command
            .env_clear()
            .env("HOME", self.0.path())
            .env("XDG_CONFIG_HOME", self.0.path().join("xdg"))
            .current_dir(self.0.path())
            .args(args);
        command
    }

    fn path(&self) -> PathBuf {
        let root = if cfg!(target_os = "macos") {
            "Library/Preferences"
        } else {
            "xdg"
        };
        self.0.path().join(root).join("askpplx/config.json")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
}

fn check(output: Output, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), stdout);
    assert_eq!(String::from_utf8(output.stderr).unwrap(), stderr);
}

#[test]
fn config_preserves_unrelated_fields_and_stays_private() {
    let home = Home::new();
    let path = home.path();
    let location = home.run(&["config", "--path"]);
    assert!(location.status.success());
    assert_eq!(
        PathBuf::from(String::from_utf8(location.stdout).unwrap().trim_end()),
        path
    );
    check(
        home.run(&["config", "--show-api-key"]),
        0,
        "No API key stored.\n",
        "",
    );
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"other":1}"#).unwrap();
    check(
        home.run(&["config", "--set-api-key", "test-example-1234"]),
        0,
        "",
        "API key stored successfully.\n",
    );
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode(), 0o100600);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n\t\"other\": 1,\n\t\"perplexityApiKey\": \"test-example-1234\"\n}"
    );
    check(
        home.command(&["config", "--show-api-key", "--clear-api-key"])
            .env("PERPLEXITY_API_KEY", "different")
            .output()
            .unwrap(),
        0,
        "API key: test...1234\n",
        "",
    );
    check(
        home.run(&["config", "--set-api-key", "second"]),
        0,
        "",
        "API key stored successfully.\n",
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n\t\"perplexityApiKey\": \"second\",\n\t\"other\": 1\n}"
    );
    check(
        home.run(&["config", "--clear-api-key"]),
        0,
        "",
        "API key cleared.\n",
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "{\n\t\"other\": 1\n}");
}

#[test]
fn help_masks_the_effective_key_including_an_explicitly_empty_override() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, r#"{"perplexityApiKey":"stored-value-1234"}"#).unwrap();
    let stored = home.run(&["-h"]);
    assert!(stored.status.success());
    assert!(
        stored.stdout.starts_with(
            b"Requires: PERPLEXITY_API_KEY (configured: stor...1234)\n\nUsage: askpplx "
        )
    );
    let short = home
        .command(&["--help"])
        .env("PERPLEXITY_API_KEY", "short")
        .output()
        .unwrap();
    assert!(
        short
            .stdout
            .starts_with(b"Requires: PERPLEXITY_API_KEY (configured: ****)\n")
    );
    let empty = home
        .command(&["--help"])
        .env("PERPLEXITY_API_KEY", "")
        .output()
        .unwrap();
    assert!(
        empty
            .stdout
            .starts_with(b"Requires:\n  - PERPLEXITY_API_KEY - MISSING!")
    );
}

#[test]
fn a_malformed_config_is_not_overwritten_or_exposed() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "not-json").unwrap();
    let output = home.run(&["config", "--clear-api-key"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.ends_with(" is not valid JSON.\n"));
    assert!(!error.contains("not-json"));
    assert_eq!(fs::read_to_string(path).unwrap(), "not-json");
}

#[test]
fn empty_argument_does_not_fall_back_to_stdin() {
    let home = Home::new();
    let (reader, mut writer) = UnixStream::pair().unwrap();
    writer.write_all(b"ignored").unwrap();
    drop(writer);
    check(
        home.command(&[""])
            .stdin(OwnedFd::from(reader))
            .output()
            .unwrap(),
        1,
        "",
        "Missing prompt.\nUsage: askpplx <prompt> OR cat <file> | askpplx -S \"Summarize this article\"\n(Note: use -S to provide an instruction with stdin input)\n(add --help for additional information)\n",
    );
}

#[test]
fn a_missing_key_precedes_a_missing_system_prompt() {
    check(
        Home::new().run(&["-s", "missing", "question"]),
        1,
        "",
        "Error: Perplexity API key is required\nSet it with: export PERPLEXITY_API_KEY='your-api-key'\nOr store it: askpplx config --set-api-key 'your-api-key'\n",
    );
}

#[test]
fn system_file_error_names_the_path() {
    check(
        Home::new()
            .command(&["--system=missing", "question"])
            .env("PERPLEXITY_API_KEY", "example")
            .output()
            .unwrap(),
        1,
        "",
        "Error: System prompt file not found: missing\n",
    );
}

#[test]
fn commander_diagnostics() {
    let home = Home::new();
    check(
        home.run(&["--jsno"]),
        1,
        "",
        "error: unknown option '--jsno'\n(Did you mean --json?)\n(add --help for additional information)\n",
    );
    check(
        home.run(&["config", "--set-api-key"]),
        1,
        "",
        "error: option '--set-api-key <key>' argument missing\n(add --help for additional information)\n",
    );
    check(
        home.run(&["-cbad"]),
        1,
        "",
        "error: option '-c, --context <size>' argument 'bad' is invalid. Allowed choices are low, medium, high.\n(add --help for additional information)\n",
    );
    check(
        home.run(&["--", "a", "--json"]),
        1,
        "",
        "error: too many arguments. Expected 1 argument but got 2: a, --json.\n(add --help for additional information)\n",
    );
}

#[test]
fn a_closed_stdout_is_successful_and_quiet() {
    let (reader, writer) = UnixStream::pair().unwrap();
    drop(reader);
    let output = Home::new()
        .command(&["--help"])
        .stdout(OwnedFd::from(writer))
        .output()
        .unwrap();
    check(output, 0, "", "");
}

#[test]
fn a_closed_stderr_preserves_the_commands_exit_status() {
    let home = Home::new();
    for (args, code) in [
        (&["--jsno"][..], 1),
        (&["config", "--clear-api-key"][..], 0),
    ] {
        let (reader, writer) = UnixStream::pair().unwrap();
        drop(reader);
        let output = home
            .command(args)
            .stderr(OwnedFd::from(writer))
            .output()
            .unwrap();
        check(output, code, "", "");
    }
}
