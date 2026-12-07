//! Black-box command-line behavior tests for the Noter executable.

use std::ffi::{OsStr, OsString};
use std::process::{Command, Output};

fn run_noter<I, S>(arguments: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new(env!("CARGO_BIN_EXE_noter"))
        .args(arguments)
        .output()
        .expect("the Noter executable should run")
}

#[test]
fn invalid_arguments_exit_unsuccessfully_with_actionable_guidance() {
    let output = run_noter(["--theme", "blue"]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("stderr should be valid UTF-8");
    assert!(stderr.contains("unknown theme `blue`; expected system, light, dark, green, or amber"));
    assert_eq!(stderr.lines().count(), 2);
    assert!(stderr.ends_with("Try `noter --help`.\n"));
    assert!(!stderr.contains("Usage:"));
}

#[test]
fn help_and_version_exit_successfully_without_starting_the_gui() {
    let help = run_noter(["--help"]);
    assert!(help.status.success());
    assert_eq!(help.stderr.as_slice(), b"");
    let help_text = String::from_utf8(help.stdout).expect("help should be valid UTF-8");
    assert!(help_text.contains("noter [OPTIONS] [--] [FILE]"));
    assert!(help_text.contains("--theme NAME     startup theme:"));
    assert!(
        help_text.contains("`noter update` prints its status whenever that window cannot open.")
    );
    assert!(help_text.contains("prints a short explanation instead of a toolkit error."));
    assert!(help_text.lines().all(|line| line.chars().count() <= 80));
    for description in [
        "open a desktop window",
        "open the terminal editor",
        "text (exact source) or markdown",
        "show this help",
        "show the version",
    ] {
        assert!(help_text.contains(description));
    }

    let version = run_noter(["--version"]);
    assert!(version.status.success());
    assert_eq!(version.stderr.as_slice(), b"");
    assert_eq!(
        String::from_utf8(version.stdout).expect("version should be valid UTF-8"),
        format!("noter {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[cfg(unix)]
fn non_unicode_option() -> OsString {
    use std::os::unix::ffi::OsStringExt;

    OsString::from_vec(vec![b'-', 0xff])
}

#[cfg(windows)]
fn non_unicode_option() -> OsString {
    use std::os::windows::ffi::OsStringExt;

    OsString::from_wide(&[u16::from(b'-'), 0xd800])
}

#[test]
fn non_unicode_option_exits_with_a_controlled_error_instead_of_panicking() {
    let output = run_noter([non_unicode_option()]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("stderr should be valid UTF-8");
    assert!(stderr.contains("option names must be valid Unicode"));
    assert!(!stderr.contains("panicked"));
}

#[test]
fn usage_errors_are_two_lines_and_file_errors_are_one_line() {
    for arguments in [
        vec!["--theme", "neon"],
        vec!["--bogus"],
        vec!["--gui", "--tui"],
    ] {
        let output = run_noter(arguments);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout.as_slice(), b"");
        let stderr = String::from_utf8(output.stderr).expect("valid stderr");
        assert_eq!(stderr.lines().count(), 2);
        assert!(stderr.ends_with("Try `noter --help`.\n"));
    }
    let temporary = tempfile::tempdir().expect("temporary directory");
    let unsafe_missing = temporary.path().join("missing-界\u{202e}\n.md");
    let output = run_noter([unsafe_missing.as_os_str()]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout.as_slice(), b"");
    let stderr = String::from_utf8(output.stderr).expect("valid stderr");
    assert_eq!(stderr.lines().count(), 1);
    assert!(stderr.starts_with("noter: cannot open"));
    assert!(!stderr.contains("Usage:"));
    assert!(!stderr.contains('\u{202e}'));

    let missing = temporary.path().join("missing-note.md");
    for arguments in [
        vec![missing.as_os_str()],
        vec![OsStr::new("--tui"), missing.as_os_str()],
    ] {
        let output = run_noter(arguments);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout.as_slice(), b"");
        let stderr = String::from_utf8(output.stderr).expect("valid stderr");
        assert_eq!(stderr.lines().count(), 1);
        assert!(stderr.starts_with("noter: cannot open"));
        assert!(stderr.contains("no such file."));
        assert!(
            stderr.contains("start noter without a file and use Save As, or create the file first")
        );
        assert!(!stderr.contains("Usage:"));
    }
}

#[test]
fn theme_cli_lists_built_ins_and_checks_valid_and_invalid_files() {
    let list = run_noter(["theme", "list"]);
    assert!(list.status.success(), "{list:?}");
    let stdout = String::from_utf8(list.stdout).expect("valid stdout");
    assert!(stdout.contains("Built-in themes:"));
    assert!(stdout.contains("dark (Dark, dark slot)"));
    assert!(stdout.contains("light (Light, light slot)"));
    assert!(stdout.contains("green (Green Screen, dark slot)"));
    assert!(stdout.contains("amber (Amber Screen, dark slot)"));

    let dir = tempfile::tempdir().expect("tempdir");
    let valid_path = dir.path().join("ocean-ink.toml");
    std::fs::write(
        &valid_path,
        "schema = 1\nname = \"Ocean Ink\"\nslot = \"dark\"\nbg = \"#0f1722\"\nsurface = \"#162130\"\ntext = \"#e6eef8\"\nmuted = \"#9cb0c8\"\naccent = \"#74b2f0\"\nsuccess = \"#78d49a\"\nwarning = \"#e8c066\"\nerror = \"#ffb3ab\"\ninfo = \"#7bc7e4\"\nselection = \"#2b4f7a\"\n",
    )
    .expect("write valid theme");
    let ok = run_noter([
        OsStr::new("theme"),
        OsStr::new("check"),
        valid_path.as_os_str(),
    ]);
    assert!(ok.status.success(), "{ok:?}");
    let ok_stdout = String::from_utf8(ok.stdout).expect("valid stdout");
    assert!(ok_stdout.contains("ok: Ocean Ink (ocean-ink, dark slot)"));

    let invalid_path = dir.path().join("low-contrast.toml");
    std::fs::write(
        &invalid_path,
        "schema = 1\nname = \"Low Contrast\"\nbg = \"#141820\"\nsurface = \"#1c222d\"\ntext = \"#5d6574\"\nmuted = \"#a2aebf\"\naccent = \"#7fb2f0\"\nsuccess = \"#7cd493\"\nwarning = \"#ecc164\"\nerror = \"#ffb3aa\"\ninfo = \"#7ec8e3\"\nselection = \"#355a8a\"\n",
    )
    .expect("write invalid theme");
    let fail = run_noter([
        OsStr::new("theme"),
        OsStr::new("check"),
        invalid_path.as_os_str(),
    ]);
    assert_eq!(fail.status.code(), Some(2));
    let fail_stderr = String::from_utf8(fail.stderr).expect("valid stderr");
    assert_eq!(fail_stderr.lines().count(), 1);
    assert!(fail_stderr.contains("text on bg"));
    assert!(fail_stderr.contains("7.0:1"));
}

#[test]
fn update_cli_help_and_invalid_arguments_do_not_require_network() {
    let help = run_noter(["update", "--help"]);
    assert!(help.status.success(), "{help:?}");
    let stdout = String::from_utf8(help.stdout).expect("valid stdout");
    assert!(stdout.contains("noter update [--check | --install]"));
    assert!(stdout.contains("`--check` and `--install`"));

    let invalid = run_noter(["update", "--bogus"]);
    assert_eq!(invalid.status.code(), Some(2));
    let stderr = String::from_utf8(invalid.stderr).expect("valid stderr");
    assert!(stderr.contains("`noter update` accepts only `--check` or `--install`"));
}

/// Runs Noter with no X11 or Wayland display and with standard streams that
/// are not terminals. `Command::output` closes standard input and captures
/// the other two streams.
#[cfg(all(unix, not(target_os = "macos")))]
fn run_noter_without_display<I, S>(arguments: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new(env!("CARGO_BIN_EXE_noter"))
        .args(arguments)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("the Noter executable should run")
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn headless_update_prints_status_without_opening_a_window() {
    let output = run_noter_without_display(["update"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).expect("stdout should be valid UTF-8");
    assert!(stdout.contains(&format!("noter {}", env!("CARGO_PKG_VERSION"))));
    assert!(stdout.contains("Noter does not check for updates in the background."));
    assert!(stdout.contains("https://github.com/blisspixel/noter/releases"));
    assert!(!stdout.contains("WinitEventLoop"));
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn headless_launch_explains_a_missing_display_without_a_toolkit_dump() {
    for arguments in [Vec::<&str>::new(), vec!["--gui"]] {
        let output = run_noter_without_display(arguments);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).expect("stderr should be valid UTF-8");
        assert!(stderr.contains("the graphical display is missing or could not be opened."));
        assert!(stderr.contains("Or use the terminal interface: noter --tui"));
        assert!(!stderr.contains("opening the terminal interface"));
        assert!(!stderr.contains("tui error"));
        assert!(!stderr.contains("WinitEventLoop"));
        assert!(!stderr.contains("XOpenDisplayFailed"));
        assert!(!stderr.contains("os error at"));
    }
}
