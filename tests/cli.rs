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

#[track_caller]
fn check(output: Output, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), stdout);
    assert_eq!(String::from_utf8(output.stderr).unwrap(), stderr);
}

#[test]
fn config_preserves_unrelated_fields_and_stays_private() {
    let home = Home::new();
    let path = home.path();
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
    let read_config =
        || serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap();
    let stored = serde_json::json!({"other": 1, "perplexityApiKey": "test-example-1234"});
    assert_eq!(read_config(), stored);
    check(
        home.command(&["config", "--show-api-key", "--clear-api-key"])
            .env("PERPLEXITY_API_KEY", "different")
            .output()
            .unwrap(),
        0,
        "API key: test...1234\n",
        "",
    );
    assert_eq!(read_config(), stored);
    check(
        home.run(&[
            "config",
            "--clear-api-key",
            "--set-api-key",
            "first",
            "--set-api-key",
            "second",
            "--show-api-key",
        ]),
        0,
        "",
        "API key stored successfully.\n",
    );
    assert_eq!(
        read_config(),
        serde_json::json!({"other": 1, "perplexityApiKey": "second"})
    );
    check(
        home.run(&["config", "--path", "--clear-api-key"]),
        0,
        "",
        "API key cleared.\n",
    );
    assert_eq!(read_config(), serde_json::json!({"other":1}));
}

const SHORT_KEY: &str = "q7X9z";

#[track_caller]
fn assert_masked(output: &std::process::Output) {
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stdout.contains("stored-value-1234"));
    assert!(!stdout.contains(SHORT_KEY));
    assert!(!stderr.contains("stored-value-1234"));
    assert!(!stderr.contains(SHORT_KEY));
}

#[test]
fn help_masks_present_keys_and_reports_an_empty_override_as_missing() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, r#"{"perplexityApiKey":"stored-value-1234"}"#).unwrap();
    let stored = home.run(&["-h"]);
    assert_masked(&stored);
    assert!(
        stored
            .stdout
            .starts_with(b"Perplexity API key (configured: stor...1234)\n\nUsage: askpplx ")
    );
    let short = home
        .command(&["--help"])
        .env("PERPLEXITY_API_KEY", SHORT_KEY)
        .output()
        .unwrap();
    assert_masked(&short);
    assert!(
        short
            .stdout
            .starts_with(b"Perplexity API key (configured: ****)\n")
    );
    let empty = home
        .command(&["--help"])
        .env("PERPLEXITY_API_KEY", "")
        .output()
        .unwrap();
    assert!(
        empty
            .stdout
            .starts_with(b"Perplexity API key missing.\nIf PERPLEXITY_API_KEY is empty, unset it to use a stored key.\nTo set a new key, run either command:\n  export PERPLEXITY_API_KEY='your-api-key'\n  askpplx config --set-api-key 'your-api-key'\n")
    );
    assert_masked(&empty);
    let text = String::from_utf8(empty.stdout).unwrap();
    assert!(text.contains("--no-stream "));
    assert!(!text.contains("--no-streaming"));
    assert!(text.contains("Write the answer and its metadata as a JSON report"));
    assert!(text.contains("Search context size (choices: low, medium, high,"));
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
        "Missing prompt. Try either command:\n  askpplx \"What is new?\"\n  cat article.txt | askpplx -S \"Summarize this article\"\nUse -S to give an instruction when reading from stdin.\nRun askpplx --help for additional information.\n",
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
fn an_unreadable_system_file_reports_the_cause() {
    check(
        Home::new()
            .command(&["--system=.", "question"])
            .env("PERPLEXITY_API_KEY", "example")
            .output()
            .unwrap(),
        1,
        "",
        "Error: Failed to read system prompt file: .: Is a directory (os error 21)\n",
    );
}

#[test]
fn empty_model_is_rejected_before_credentials_are_checked() {
    let home = Home::new();
    let error = "error: option '-m, --model <model>' requires a preset or model ID containing a non-whitespace character\nRun askpplx --help for additional information.\n";
    check(home.run(&["--model=", "question"]), 1, "", error);
    check(home.run(&["-m", "", "question"]), 1, "", error);
    check(home.run(&["--model", "  ", "question"]), 1, "", error);
}

#[test]
fn cli_argument_errors_suggest_command_specific_help() {
    let home = Home::new();
    let typo = "error: unknown option '--jsno'\n(Did you mean --json?)\nRun askpplx --help for additional information.\n";
    check(home.run(&["--jsno"]), 1, "", typo);
    check(
        home.run(&["config", "--jsno"]),
        1,
        "",
        "error: unknown option '--jsno'\nRun askpplx config --help for additional information.\n",
    );
    check(
        home.run(&["config", "--vsion"]),
        1,
        "",
        "error: unknown option '--vsion'\n(Did you mean --version?)\nRun askpplx config --help for additional information.\n",
    );
    check(home.run(&["--jsno", "--", "--help"]), 1, "", typo);
    check(
        home.run(&["config", "--set-api-key"]),
        1,
        "",
        "error: option '--set-api-key <key>' argument missing\nRun askpplx config --help for additional information.\n",
    );
    check(
        home.run(&["-cbad"]),
        1,
        "",
        "error: option '-c, --context <size>' argument 'bad' is invalid. Allowed choices are low, medium, high.\nRun askpplx --help for additional information.\n",
    );
    check(
        home.run(&["--", "a", "--json"]),
        1,
        "",
        "error: too many arguments. Expected at most 1 prompt argument but got 2: a, --json.\nRun askpplx --help for additional information.\n",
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
    let closed = |args: &[&str]| {
        let (reader, writer) = UnixStream::pair().unwrap();
        drop(reader);
        home.command(args)
            .stderr(OwnedFd::from(writer))
            .output()
            .unwrap()
    };
    check(closed(&["--jsno"]), 1, "", "");
    check(closed(&["config", "--clear-api-key"]), 0, "", "");
}

#[test]
fn config_preserves_unknown_numbers_and_rejects_malformed_utf8() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        r#"{"other":[9007199254740993,18446744073709551617]}"#,
    )
    .unwrap();
    check(
        home.run(&["config", "--set-api-key", "example"]),
        0,
        "",
        "API key stored successfully.\n",
    );
    check(
        home.run(&["config", "--clear-api-key"]),
        0,
        "",
        "API key cleared.\n",
    );
    let fields: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>> =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(
        fields["other"].get(),
        "[9007199254740993,18446744073709551617]"
    );
    let invalid = b"{\"other\":\"\xff\"}";
    fs::write(&path, invalid).unwrap();
    let output = home.run(&["config", "--clear-api-key"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.ends_with(b"is not valid JSON.\n"));
    assert_eq!(fs::read(&path).unwrap(), invalid);
}

#[test]
fn invalid_path_bytes_do_not_select_a_different_prompt() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let home = Home::new();
    fs::create_dir(home.0.path().join("prompt-�")).unwrap();
    let output = home
        .command(&["question"])
        .arg(OsStr::from_bytes(b"--system=prompt-\xff"))
        .env("PERPLEXITY_API_KEY", "fake")
        .output()
        .unwrap();
    check(
        output,
        1,
        "",
        "Error: System prompt file not found: prompt-�\n",
    );
}

#[test]
fn help_is_available_even_when_config_cannot_be_read() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"{\"other\":\"\xff\"}").unwrap();
    let output = home.run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(
        output
            .stdout
            .starts_with(b"Perplexity API key (configuration unavailable)\n\nUsage: askpplx ")
    );
    assert!(output.stderr.ends_with(b"is not valid JSON.\n"));
}

#[test]
fn empty_override_explains_why_the_stored_key_is_not_used() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"perplexityApiKey":"stored"}"#).unwrap();
    let output = home
        .command(&["-s", "missing", "question"])
        .env("PERPLEXITY_API_KEY", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        output
            .stderr
            .ends_with(b"Unset PERPLEXITY_API_KEY to use a stored key.\n")
    );
}

#[test]
fn config_binds_a_key_even_when_it_looks_like_a_model_option() {
    let home = Home::new();
    check(
        home.run(&["config", "--set-api-key", "-mexample"]),
        0,
        "",
        "API key stored successfully.\n",
    );
    let stored = fs::read(home.path()).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(value["perplexityApiKey"], "-mexample");
    check(
        home.run(&["config", "--set-api-key=-mother"]),
        0,
        "",
        "API key stored successfully.\n",
    );
    let value: serde_json::Value = serde_json::from_slice(&fs::read(home.path()).unwrap()).unwrap();
    assert_eq!(value["perplexityApiKey"], "-mother");
}

#[test]
fn config_path_preserves_non_utf8_directory_names() {
    use std::os::unix::ffi::OsStrExt;
    let home = Home::new();
    let out = home
        .command(&["config", "--path"])
        .env("HOME", std::ffi::OsStr::from_bytes(b"/home-\xff"))
        .env("XDG_CONFIG_HOME", std::ffi::OsStr::from_bytes(b"/xdg-\xff"))
        .output()
        .unwrap();
    assert!(out.status.success());
    #[cfg(target_os = "macos")]
    assert_eq!(
        out.stdout,
        b"/home-\xff/Library/Preferences/askpplx/config.json\n"
    );
    #[cfg(not(target_os = "macos"))]
    assert_eq!(out.stdout, b"/xdg-\xff/askpplx/config.json\n");
}

#[test]
fn config_accepts_global_flags_on_either_side_of_the_command() {
    let home = Home::new();
    check(
        home.run(&["-m", "fast", "config", "--show-api-key"]),
        0,
        "No API key stored.\n",
        "",
    );
    check(
        home.run(&["config", "-m", "fast", "--show-api-key"]),
        0,
        "No API key stored.\n",
        "",
    );
}

#[test]
fn an_empty_key_cannot_select_another_config_action() {
    let home = Home::new();
    let path = home.path();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, r#"{"perplexityApiKey":"original"}"#).unwrap();
    let error = "error: option '--set-api-key <key>' requires an API key containing a non-whitespace character\nRun askpplx config --help for additional information.\n";
    check(home.run(&["config", "--set-api-key="]), 1, "", error);
    check(
        home.run(&["config", "--set-api-key", "", "--clear-api-key"]),
        1,
        "",
        error,
    );
    check(home.run(&["config", "--set-api-key", "  "]), 1, "", error);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        r#"{"perplexityApiKey":"original"}"#
    );
}
