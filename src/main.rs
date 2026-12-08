//! Noter, a focused cross-platform text and Markdown editor.
//!
//! See `README.md` and `docs/ROADMAP.md` for verified behavior, current
//! limitations, and the release plan.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bounded_text_input;
mod crash_recovery;
mod desktop_session;
#[cfg(all(unix, not(target_os = "macos")))]
mod display_runtime;
mod editor_settings;
mod find_ui;
mod font_fallback;
mod go_to_line_ui;
mod idle_screen;
mod keyboard_nav;
mod markdown_ui;
mod save_status;
mod theme;
mod tui;
mod updater;
mod user_themes;

#[cfg(test)]
pub(crate) trait HeadlessRunUiExt {
    fn run_headless_ui(
        &self,
        new_input: eframe::egui::RawInput,
        run_ui: impl FnMut(&mut eframe::egui::Ui),
    ) -> eframe::egui::FullOutput;
}

#[cfg(test)]
impl HeadlessRunUiExt for eframe::egui::Context {
    fn run_headless_ui(
        &self,
        new_input: eframe::egui::RawInput,
        run_ui: impl FnMut(&mut eframe::egui::Ui),
    ) -> eframe::egui::FullOutput {
        let mut output = self.run_ui(new_input, run_ui);
        output.textures_delta.clear();
        output
    }
}

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use app::{DocumentView, InterfaceRequest, LaunchOptions, NoterApp, RELEASES_URL, UPDATE_STATUS};
use noter::core::file_observation::preflight_regular_file;
use noter::core::terminal_text::escaped_cli_path;
use theme::AppTheme;

const HELP: &str = "Noter\n\nUsage:\n  noter [OPTIONS] [--] [FILE]\n  noter theme list\n  noter theme check FILE\n  noter update [--check | --install]\n\nOptions:\n  --gui            open a desktop window\n  --tui            open the terminal editor\n  --theme NAME     startup theme: system, light, dark, green, amber\n  --view NAME      text (exact source) or markdown\n  -h, --help       show this help\n  -V, --version    show the version\n\nWindow defaults: saved theme or Dark; view follows the file type.\nThe terminal follows the host colors and ignores --theme.\nIt starts in Text Mode. A non-empty NO_COLOR turns color off.\nFILE must name an existing readable file; Noter never creates it for you.\n`noter theme list` and `noter theme check FILE` inspect local theme files.\n`noter update` shows update status locally; `--check` and `--install`\nexplicitly check or install verified GitHub releases only when asked.\nOption values are case-insensitive.\n\nWithout --gui or --tui, Noter opens a window. On non-macOS Unix, such as\nLinux or BSD, with no DISPLAY, WAYLAND_DISPLAY, or WAYLAND_SOCKET and a\nterminal on standard input and output, it opens the terminal interface\ninstead. `noter update` prints its status whenever that window cannot open.\nA missing display with no terminal, or a named display that cannot be\nreached, prints a short explanation instead of a toolkit error. `--gui`\ndoes not open the terminal interface when no display is available.";
const THEME_ERROR_VALUES: &str = "system, light, dark, green, or amber";

fn main() -> eframe::Result {
    let request = match parse_launch_request(std::env::args_os().skip(1)) {
        Ok(request) => request,
        Err(message) => {
            write_line(
                std::io::stderr().lock(),
                &format!("noter: {message}\nTry `noter --help`."),
            );
            std::process::exit(2);
        }
    };
    let launch = match request {
        LaunchRequest::Run(launch) => launch,
        LaunchRequest::Help => {
            write_line(std::io::stdout().lock(), HELP);
            return Ok(());
        }
        LaunchRequest::Version => {
            write_line(
                std::io::stdout().lock(),
                &format!("noter {}", env!("CARGO_PKG_VERSION")),
            );
            return Ok(());
        }
        LaunchRequest::ThemeList => {
            write_line(std::io::stdout().lock(), &format_theme_list());
            return Ok(());
        }
        LaunchRequest::ThemeCheck(path) => match user_themes::load_user_theme_file(&path) {
            Ok(theme) => {
                write_line(
                    std::io::stdout().lock(),
                    &format!(
                        "ok: {} ({}, {} slot)",
                        theme.name,
                        theme.slug,
                        theme.slot.as_str()
                    ),
                );
                return Ok(());
            }
            Err(error) => {
                write_line(std::io::stderr().lock(), &format!("noter: {error}"));
                std::process::exit(2);
            }
        },
        LaunchRequest::UpdateCheck => match updater::check_for_updates() {
            Ok(report) => {
                write_line(
                    std::io::stdout().lock(),
                    &updater::format_check_report(&report),
                );
                return Ok(());
            }
            Err(error) => {
                write_line(std::io::stderr().lock(), &format!("noter: {error}"));
                std::process::exit(1);
            }
        },
        LaunchRequest::UpdateInstall => {
            if let Err(error) = run_cli_update_install() {
                write_line(std::io::stderr().lock(), &format!("noter: {error}"));
                std::process::exit(1);
            }
            return Ok(());
        }
    };

    if let Some(path) = launch.initial_path.as_deref()
        && let Err(message) = check_document_argument(path)
    {
        write_line(std::io::stderr().lock(), &format!("noter: {message}"));
        std::process::exit(2);
    }

    let environment = LaunchEnvironment::current();
    let interface = choose_interface(launch.interface, environment);
    match displayless_startup(launch.interface, launch.show_updates, environment) {
        Some(DisplaylessStartup::UpdateStatus) => {
            write_line(std::io::stdout().lock(), &update_status_text());
            return Ok(());
        }
        Some(DisplaylessStartup::MissingDisplay) => explain_missing_display(),
        None => {}
    }
    if interface == Interface::TerminalFallback {
        write_line(
            std::io::stderr().lock(),
            "noter: no graphical display found; opening the terminal interface",
        );
    }
    if interface != Interface::Window {
        if let Err(error) = tui::run(&launch) {
            write_line(
                std::io::stderr().lock(),
                &format!("noter: tui error: {error}"),
            );
            std::process::exit(1);
        }
        return Ok(());
    }

    open_window(launch)
}

/// Opens the desktop window after the launch has chosen that interface.
fn open_window(launch: LaunchOptions) -> eframe::Result {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let named = |name: &str| display_variable_names_server(std::env::var_os(name).as_deref());
        let wayland = named("WAYLAND_DISPLAY") || named("WAYLAND_SOCKET");
        let backend = display_runtime::DisplayBackend::from_environment(wayland);
        let missing = display_runtime::missing(backend, noter_platform::unix_shared_library_loads);
        if !missing.is_empty() {
            write_line(
                std::io::stderr().lock(),
                &format!("noter: {}", display_runtime::describe(&missing)),
            );
            std::process::exit(1);
        }
    }

    let screenshot_qa = launch.screenshot_path.is_some();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size(if screenshot_qa {
            [1200.0, 760.0]
        } else {
            [900.0, 700.0]
        })
        .with_min_inner_size([420.0, 300.0])
        .with_transparent(false);
    // Linux persistence already lowercases the window title, so `noter` keeps
    // the existing `~/.local/share/noter` directory. macOS and Windows store
    // `Noter` and `noter` separately, so the id stays Linux-only.
    #[cfg(target_os = "linux")]
    {
        viewport = viewport.with_app_id("noter");
    }
    if screenshot_qa {
        viewport = viewport.with_resizable(false);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    let is_wayland = {
        let named = |name: &str| display_variable_names_server(std::env::var_os(name).as_deref());
        named("WAYLAND_DISPLAY") || named("WAYLAND_SOCKET")
    };
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let is_wayland = false;
    let options = native_options(viewport, is_wayland);
    let show_updates = launch.show_updates;

    let launched = eframe::run_native(
        "Noter",
        options,
        Box::new(move |cc| Ok(Box::new(NoterApp::new(cc, &launch)))),
    );
    if let Err(error) = &launched
        && unreachable_display(&error.to_string())
    {
        if show_updates {
            write_line(std::io::stdout().lock(), &update_status_text());
            return Ok(());
        }
        explain_missing_display();
    }
    launched
}

fn native_options(
    viewport: eframe::egui::ViewportBuilder,
    is_wayland: bool,
) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport,
        glow_options: eframe::egui_glow::GlowConfiguration {
            vsync: !is_wayland,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Writes one command-line message where the launching shell can see it.
///
/// Release builds on Windows link as a graphical subsystem so opening a
/// document never flashes a console window. Such a process inherits no console
/// at all, so this binds the parent's before writing or the message is lost.
///
/// Every caller exits immediately afterwards, which is what makes attaching
/// safe here: a session that goes on to open a window never binds itself to a
/// console whose closure would terminate it with unsaved work.
fn write_line(mut writer: impl std::io::Write, message: &str) {
    let _ = noter_platform::attach_parent_console();
    let _ = writeln!(writer, "{message}");
}

#[derive(Debug, PartialEq, Eq)]
enum LaunchRequest {
    Run(LaunchOptions),
    Help,
    Version,
    ThemeList,
    ThemeCheck(PathBuf),
    UpdateCheck,
    UpdateInstall,
}

fn confirm_update_prompt(
    reader: &mut impl std::io::BufRead,
    writer: &mut impl std::io::Write,
    version: &str,
    archive_name: &str,
) -> std::io::Result<bool> {
    use std::io::{BufRead as _, Read as _};

    write!(
        writer,
        "Download, verify SHA-256, and install Noter {version} ({archive_name})? [y/N]: "
    )?;
    writer.flush()?;
    let mut answer = String::new();
    let read = reader.by_ref().take(256).read_line(&mut answer)?;
    if read == 0 {
        return Ok(false);
    }
    let trimmed = answer.trim();
    Ok(trimmed.eq_ignore_ascii_case("y") || trimmed.eq_ignore_ascii_case("yes"))
}

fn run_cli_update_install() -> Result<(), String> {
    let report = updater::check_for_updates()?;
    write_line(
        std::io::stdout().lock(),
        &updater::format_check_report(&report),
    );
    if report.availability != updater::UpdateAvailability::UpdateAvailable {
        return Ok(());
    }
    if let Some(manager) = report.managed_by {
        return Err(manager.guidance().to_owned());
    }
    let asset = report.asset.ok_or_else(|| {
        "No prebuilt release archive is available for this operating system and CPU.".to_owned()
    })?;
    let confirmed = confirm_update_prompt(
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
        &report.latest.version,
        asset.archive_name,
    )
    .map_err(|error| format!("Could not read update confirmation: {error}"))?;
    if !confirmed {
        write_line(
            std::io::stdout().lock(),
            "Update cancelled. Current installation was left unchanged.",
        );
        return Ok(());
    }
    let summary = updater::install_verified_update(&report)?;
    write_line(std::io::stdout().lock(), &summary);
    Ok(())
}

fn format_theme_list() -> String {
    let mut lines = Vec::new();
    lines.push("Built-in themes:".to_owned());
    for built_in in theme::BuiltInTheme::ALL {
        lines.push(format!(
            "  {} ({}, {} slot)",
            built_in.slug(),
            built_in.label(),
            built_in.default_slot().as_str()
        ));
    }
    if let Some(dir) = user_themes::default_themes_dir() {
        let scan = user_themes::scan_user_themes(&dir);
        lines.push(format!("User themes ({}):", escaped_cli_path(&dir)));
        if scan.themes.is_empty() && scan.errors.is_empty() {
            lines.push("  (none)".to_owned());
        } else {
            for user in scan.themes {
                lines.push(format!(
                    "  {} ({}, {} slot)",
                    user.slug,
                    user.name,
                    user.slot.as_str()
                ));
            }
            for error in scan.errors {
                lines.push(format!("  rejected: {error}"));
            }
        }
    }
    lines.join("\n")
}

fn parse_theme_subcommand(
    args: &mut impl Iterator<Item = OsString>,
) -> Result<LaunchRequest, String> {
    let Some(subcommand) = args.next() else {
        return Err("`noter theme` requires `list` or `check FILE`".to_owned());
    };
    if subcommand == OsStr::new("-h") || subcommand == OsStr::new("--help") {
        return Ok(LaunchRequest::Help);
    }
    if subcommand == OsStr::new("list") {
        if args.next().is_some() {
            return Err("`noter theme list` does not accept additional arguments".to_owned());
        }
        return Ok(LaunchRequest::ThemeList);
    }
    if subcommand == OsStr::new("check") {
        let Some(path) = args.next() else {
            return Err("`noter theme check` requires a theme file path".to_owned());
        };
        if path == OsStr::new("-h") || path == OsStr::new("--help") {
            return Ok(LaunchRequest::Help);
        }
        if args.next().is_some() {
            return Err("`noter theme check` accepts only one file path".to_owned());
        }
        return Ok(LaunchRequest::ThemeCheck(PathBuf::from(path)));
    }
    Err("`noter theme` expects `list` or `check FILE`".to_owned())
}

fn parse_update_subcommand(
    args: &mut impl Iterator<Item = OsString>,
) -> Result<LaunchRequest, String> {
    if let Some(argument) = args.next() {
        // Asking a command what it does must never be the error case.
        if argument == OsStr::new("-h") || argument == OsStr::new("--help") {
            return Ok(LaunchRequest::Help);
        }
        if argument == OsStr::new("--check") {
            if args.next().is_some() {
                return Err(
                    "`noter update --check` does not accept additional arguments".to_owned(),
                );
            }
            return Ok(LaunchRequest::UpdateCheck);
        }
        if argument == OsStr::new("--install") {
            if args.next().is_some() {
                return Err(
                    "`noter update --install` does not accept additional arguments".to_owned(),
                );
            }
            return Ok(LaunchRequest::UpdateInstall);
        }
        return Err("`noter update` accepts only `--check` or `--install`".to_owned());
    }
    Ok(LaunchRequest::Run(LaunchOptions {
        show_updates: true,
        ..LaunchOptions::default()
    }))
}

fn parse_launch_request(args: impl IntoIterator<Item = OsString>) -> Result<LaunchRequest, String> {
    let mut args = args.into_iter().peekable();
    if args
        .peek()
        .is_some_and(|argument| argument == OsStr::new("theme"))
    {
        args.next();
        return parse_theme_subcommand(&mut args);
    }
    if args
        .peek()
        .is_some_and(|argument| argument == OsStr::new("update"))
    {
        args.next();
        return parse_update_subcommand(&mut args);
    }

    let mut options = LaunchOptions::default();
    let mut options_finished = false;
    while let Some(argument) = args.next() {
        if !options_finished && argument == OsStr::new("--") {
            options_finished = true;
        } else if !options_finished
            && (argument == OsStr::new("-h") || argument == OsStr::new("--help"))
        {
            return Ok(LaunchRequest::Help);
        } else if !options_finished
            && (argument == OsStr::new("-V") || argument == OsStr::new("--version"))
        {
            return Ok(LaunchRequest::Version);
        } else if !options_finished && argument == OsStr::new("--tui") {
            options.interface = combine_interface(options.interface, InterfaceRequest::Tui)?;
        } else if !options_finished && argument == OsStr::new("--gui") {
            options.interface = combine_interface(options.interface, InterfaceRequest::Gui)?;
        } else if !options_finished && argument == OsStr::new("--theme") {
            let value = args
                .next()
                .ok_or_else(|| format!("`--theme` requires {THEME_ERROR_VALUES}"))?;
            let value = unicode_option_value("--theme", value)?;
            options.theme = Some(parse_theme(&value)?);
        } else if !options_finished && argument == OsStr::new("--view") {
            let value = args
                .next()
                .ok_or_else(|| "`--view` requires text or markdown".to_owned())?;
            let value = unicode_option_value("--view", value)?;
            options.view = Some(parse_view(&value)?);
        } else if !options_finished && argument == OsStr::new("--screenshot") {
            if !cfg!(feature = "screenshot-qa") {
                return Err(
                    "`--screenshot` requires a build with feature `screenshot-qa`".to_owned(),
                );
            }
            let value = args
                .next()
                .ok_or_else(|| "`--screenshot` requires an output path".to_owned())?;
            options.screenshot_path = Some(PathBuf::from(value));
        } else if !options_finished && argument == OsStr::new("--screenshot-idle") {
            if !cfg!(feature = "screenshot-qa") {
                return Err(
                    "`--screenshot-idle` requires a build with feature `screenshot-qa`".to_owned(),
                );
            }
            options.screenshot_idle = true;
        } else if !options_finished && argument.to_string_lossy().starts_with('-') {
            let Some(argument) = argument.to_str() else {
                return Err("option names must be valid Unicode".to_owned());
            };
            return Err(format!("unknown option `{}`", escaped_cli_value(argument)));
        } else if options.initial_path.is_none() {
            options.initial_path = Some(PathBuf::from(argument));
        } else {
            return Err("only one document path may be opened at startup".to_owned());
        }
    }
    if options.screenshot_idle && options.screenshot_path.is_none() {
        return Err("`--screenshot-idle` requires `--screenshot PATH`".to_owned());
    }
    Ok(LaunchRequest::Run(options))
}

/// Accepts a repeated interface option but rejects contradictory ones.
fn combine_interface(
    current: InterfaceRequest,
    requested: InterfaceRequest,
) -> Result<InterfaceRequest, String> {
    if current == InterfaceRequest::Auto || current == requested {
        Ok(requested)
    } else {
        Err("`--gui` and `--tui` cannot be combined".to_owned())
    }
}

/// The interface a launch actually opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Interface {
    Window,
    Terminal,
    /// The terminal interface chosen because no window can be shown.
    TerminalFallback,
}

/// Launch facts that decide the interface when the command line does not.
#[derive(Clone, Copy, Debug)]
struct LaunchEnvironment {
    /// Windows can only be shown through an X11 or Wayland display server.
    ///
    /// This holds for Linux, the BSDs, and other non-macOS Unix systems. It
    /// does not hold for macOS, whose native window server needs no
    /// `DISPLAY`, or for Windows.
    needs_display_server: bool,
    display_server_present: bool,
    /// Standard input and standard output are both interactive terminals.
    interactive_terminal: bool,
}

impl LaunchEnvironment {
    fn current() -> Self {
        let named = |name: &str| display_variable_names_server(std::env::var_os(name).as_deref());
        Self {
            needs_display_server: cfg!(all(unix, not(target_os = "macos"))),
            display_server_present: named("DISPLAY")
                || named("WAYLAND_DISPLAY")
                || named("WAYLAND_SOCKET"),
            interactive_terminal: noter_platform::is_terminal_stdin()
                && noter_platform::is_terminal_stdout(),
        }
    }
}

/// Returns whether a display variable names a server.
///
/// An empty value names nothing, and toolkits fail to connect with it exactly
/// as if the variable were unset.
fn display_variable_names_server(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

/// Chooses the interface for one launch.
///
/// An explicit request always wins. Otherwise the window opens unless it
/// cannot: only a display-server platform with no display, launched from an
/// interactive terminal, falls back to the terminal interface. A launch with
/// no terminal still selects the window here. [`displayless_startup`] stops
/// that launch before the toolkit runs, because a terminal interface with no
/// terminal would fail less clearly.
const fn choose_interface(request: InterfaceRequest, environment: LaunchEnvironment) -> Interface {
    match request {
        InterfaceRequest::Tui => Interface::Terminal,
        InterfaceRequest::Auto
            if environment.needs_display_server
                && !environment.display_server_present
                && environment.interactive_terminal =>
        {
            Interface::TerminalFallback
        }
        InterfaceRequest::Gui | InterfaceRequest::Auto => Interface::Window,
    }
}

/// The update status for a launch that cannot show the status window.
fn update_status_text() -> String {
    format!(
        "noter {}\n{UPDATE_STATUS}\nReleases: {RELEASES_URL}",
        env!("CARGO_PKG_VERSION")
    )
}

/// A launch that must finish before the window toolkit runs.
///
/// A named display still goes to the window path. If that connection fails,
/// [`unreachable_display`] turns the toolkit error into the same explanation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DisplaylessStartup {
    /// `noter update` prints the local status and exits successfully.
    UpdateStatus,
    /// The editor cannot open a window or a terminal, so it explains and exits.
    MissingDisplay,
}

/// Decides the launches that finish before the window toolkit runs.
///
/// On a platform that needs a display server, an empty or absent `DISPLAY`,
/// `WAYLAND_DISPLAY`, and `WAYLAND_SOCKET` cannot open a window. `noter update`
/// prints its status instead. An explicit terminal request, or an automatic
/// launch from an interactive terminal, still opens the terminal interface.
/// Every other launch on that platform stops with [`missing_display_hint`].
/// macOS, Windows, and a named display continue.
const fn displayless_startup(
    request: InterfaceRequest,
    show_updates: bool,
    environment: LaunchEnvironment,
) -> Option<DisplaylessStartup> {
    if !environment.needs_display_server || environment.display_server_present {
        return None;
    }
    if show_updates {
        return Some(DisplaylessStartup::UpdateStatus);
    }
    match request {
        InterfaceRequest::Tui => None,
        InterfaceRequest::Auto if environment.interactive_terminal => None,
        InterfaceRequest::Auto | InterfaceRequest::Gui => Some(DisplaylessStartup::MissingDisplay),
    }
}

/// The explanation for a missing display or a display that cannot be opened.
const fn missing_display_hint() -> &'static str {
    "the graphical display is missing or could not be opened.\n\
     Or use the terminal interface: noter --tui"
}

/// Writes the missing-display explanation and exits unsuccessfully.
fn explain_missing_display() -> ! {
    write_line(
        std::io::stderr().lock(),
        &format!("noter: {}", missing_display_hint()),
    );
    std::process::exit(1);
}

/// Reports whether `message` is a display the window toolkit could not open.
///
/// The matched sentences are the stable `Display` text from winit 0.30 and
/// wayland-client 0.31. Other toolkit failures, including a missing graphics
/// library reported by a different sentence, stay visible as their own errors.
fn unreachable_display(message: &str) -> bool {
    message.contains("neither WAYLAND_DISPLAY nor WAYLAND_SOCKET")
        || message.contains("Failed to open connection to X server")
        || message.contains("Could not find wayland compositor")
        || message.contains("WAYLAND_SOCKET was set but contained garbage")
}

/// Rejects a startup document argument that cannot name an openable file.
///
/// A mistyped path, a directory, or a file the user cannot read is an argument
/// mistake, so it fails on the command line exactly like an invalid `--theme`
/// rather than opening a window that looks like a new blank document. Problems
/// with the file's *content*, such as invalid UTF-8 or an oversized document,
/// still open the window and report there, because those also arrive from the
/// Open dialog and from a desktop file association.
fn check_document_argument(path: &Path) -> Result<(), String> {
    let cannot_open = |reason: &str| format!("cannot open `{}`: {reason}", escaped_cli_path(path));
    preflight_regular_file(path).map_err(|error| cannot_open(&open_failure(&error)))
}

/// Describes a filesystem failure without leaking the operating-system code.
fn open_failure(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "no such file. Noter does not create files from the command line; start noter without a file and use Save As, or create the file first".to_owned(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        _ => error.to_string(),
    }
}

fn unicode_option_value(option: &str, value: OsString) -> Result<String, String> {
    value
        .into_string()
        .map_err(|_| format!("`{option}` value must be valid Unicode"))
}

fn parse_theme(value: &str) -> Result<AppTheme, String> {
    AppTheme::from_storage_value(&value.to_ascii_lowercase()).ok_or_else(|| {
        format!(
            "unknown theme `{}`; expected {THEME_ERROR_VALUES}",
            escaped_cli_value(value)
        )
    })
}

fn parse_view(value: &str) -> Result<DocumentView, String> {
    match value.to_ascii_lowercase().as_str() {
        "text" => Ok(DocumentView::Text),
        "markdown" => Ok(DocumentView::Markdown),
        _ => Err(format!(
            "unknown document view `{}`; expected text or markdown",
            escaped_cli_value(value)
        )),
    }
}

fn escaped_cli_value(value: &str) -> String {
    value.escape_debug().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ClosedOutput;

    impl std::io::Write for ClosedOutput {
        fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn parse(arguments: &[&str]) -> Result<LaunchRequest, String> {
        parse_launch_request(arguments.iter().map(OsString::from))
    }

    fn run_options(arguments: &[&str]) -> LaunchOptions {
        match parse(arguments) {
            Ok(LaunchRequest::Run(options)) => options,
            other => panic!("the arguments should launch the application: {other:?}"),
        }
    }

    const fn environment(
        needs_display_server: bool,
        display_server_present: bool,
        interactive_terminal: bool,
    ) -> LaunchEnvironment {
        LaunchEnvironment {
            needs_display_server,
            display_server_present,
            interactive_terminal,
        }
    }

    #[test]
    fn platforms_without_display_servers_always_open_the_window() {
        // macOS and Windows show windows without an X11 or Wayland server.
        for display_server_present in [false, true] {
            for interactive_terminal in [false, true] {
                let launch = environment(false, display_server_present, interactive_terminal);
                assert_eq!(
                    choose_interface(InterfaceRequest::Auto, launch),
                    Interface::Window
                );
            }
        }
    }

    #[test]
    fn display_server_platforms_fall_back_only_from_a_headless_terminal() {
        assert_eq!(
            choose_interface(InterfaceRequest::Auto, environment(true, false, true)),
            Interface::TerminalFallback
        );
        // A desktop session opens the window even from a terminal.
        assert_eq!(
            choose_interface(InterfaceRequest::Auto, environment(true, true, true)),
            Interface::Window
        );
        // A launcher without a terminal cannot host the terminal interface.
        // displayless_startup stops this selection before the toolkit runs.
        assert_eq!(
            choose_interface(InterfaceRequest::Auto, environment(true, false, false)),
            Interface::Window
        );
    }

    #[test]
    fn a_missing_display_is_explained_before_the_toolkit_runs() {
        let headless = environment(true, false, false);
        let terminal = environment(true, false, true);
        let named = environment(true, true, false);

        assert_eq!(
            displayless_startup(InterfaceRequest::Auto, true, headless),
            Some(DisplaylessStartup::UpdateStatus)
        );
        assert_eq!(
            displayless_startup(InterfaceRequest::Auto, true, terminal),
            Some(DisplaylessStartup::UpdateStatus)
        );
        // An interactive terminal still opens the terminal interface.
        assert_eq!(
            displayless_startup(InterfaceRequest::Auto, false, terminal),
            None
        );
        assert_eq!(
            displayless_startup(InterfaceRequest::Auto, false, headless),
            Some(DisplaylessStartup::MissingDisplay)
        );
        // `--gui` does not fall through to the terminal interface.
        assert_eq!(
            displayless_startup(InterfaceRequest::Gui, false, terminal),
            Some(DisplaylessStartup::MissingDisplay)
        );
        assert_eq!(
            displayless_startup(InterfaceRequest::Tui, false, headless),
            None
        );
        // A named display still tries the window, including `noter update`.
        assert_eq!(
            displayless_startup(InterfaceRequest::Auto, false, named),
            None
        );
        assert_eq!(
            displayless_startup(InterfaceRequest::Auto, true, named),
            None
        );
        assert_eq!(
            displayless_startup(InterfaceRequest::Gui, false, named),
            None
        );
    }

    #[test]
    fn platforms_without_a_display_server_do_not_claim_one_is_missing() {
        for present in [false, true] {
            for terminal in [false, true] {
                for request in [
                    InterfaceRequest::Auto,
                    InterfaceRequest::Gui,
                    InterfaceRequest::Tui,
                ] {
                    for show_updates in [false, true] {
                        assert_eq!(
                            displayless_startup(
                                request,
                                show_updates,
                                environment(false, present, terminal)
                            ),
                            None
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn only_an_unreachable_display_becomes_the_plain_hint() {
        let hint = missing_display_hint();
        assert!(hint.contains("noter --tui"));
        assert!(hint.contains("the graphical display is missing or could not be opened."));
        assert!(!hint.contains("WinitEventLoop"));
        assert!(!hint.contains("os error at"));

        assert!(unreachable_display(
            "winit EventLoopError: os error at platform_impl/linux/mod.rs:762: neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set."
        ));
        assert!(unreachable_display(
            "neither WAYLAND_DISPLAY nor WAYLAND_SOCKET is set; note: enable the `winit/x11` feature to support X11"
        ));
        assert!(unreachable_display(
            "winit EventLoopError: os error at xdisplay.rs:83: Failed to open connection to X server"
        ));
        assert!(unreachable_display("Could not find wayland compositor"));
        assert!(unreachable_display(
            "WAYLAND_SOCKET was set but contained garbage"
        ));

        for unrelated in [
            "",
            "WinitEventLoop",
            "XOpenDisplayFailed",
            "glutin error: failed to create a context",
            "egui_glow: shader compilation failed",
            "app creation error: boom",
            "Failed to load one of xlib's shared libraries",
            "The wayland library could not be loaded",
            "Exit Failure: 1",
        ] {
            assert!(!unreachable_display(unrelated), "{unrelated}");
        }
    }

    #[test]
    fn explicit_interface_requests_are_never_overridden() {
        for needs in [false, true] {
            for present in [false, true] {
                for terminal in [false, true] {
                    let launch = environment(needs, present, terminal);
                    assert_eq!(
                        choose_interface(InterfaceRequest::Gui, launch),
                        Interface::Window
                    );
                    assert_eq!(
                        choose_interface(InterfaceRequest::Tui, launch),
                        Interface::Terminal
                    );
                }
            }
        }
    }

    #[test]
    fn interface_options_parse_and_reject_contradictions() {
        assert_eq!(run_options(&[]).interface, InterfaceRequest::Auto);
        assert_eq!(run_options(&["--gui"]).interface, InterfaceRequest::Gui);
        assert_eq!(
            run_options(&["--tui", "--tui"]).interface,
            InterfaceRequest::Tui
        );
        for arguments in [["--gui", "--tui"], ["--tui", "--gui"]] {
            assert_eq!(
                parse(&arguments).expect_err("contradictory interfaces must fail"),
                "`--gui` and `--tui` cannot be combined"
            );
        }
        // After `--`, an interface option is a document name.
        let options = run_options(&["--", "--gui"]);
        assert_eq!(options.interface, InterfaceRequest::Auto);
        assert_eq!(options.initial_path, Some(PathBuf::from("--gui")));
    }

    #[test]
    fn empty_display_variables_name_no_server() {
        assert!(!display_variable_names_server(None));
        assert!(!display_variable_names_server(Some(OsStr::new(""))));
        assert!(display_variable_names_server(Some(OsStr::new(":0"))));
        assert!(display_variable_names_server(Some(OsStr::new("wayland-0"))));
    }

    #[test]
    fn native_options_disables_vsync_under_wayland_to_prevent_hidden_surface_deadlocks() {
        let wayland_options = native_options(eframe::egui::ViewportBuilder::default(), true);
        assert!(!wayland_options.glow_options.vsync);

        let default_options = native_options(eframe::egui::ViewportBuilder::default(), false);
        assert!(default_options.glow_options.vsync);
    }

    #[test]
    fn headless_update_status_names_version_policy_and_releases() {
        let text = update_status_text();
        assert!(text.starts_with(&format!("noter {}\n", env!("CARGO_PKG_VERSION"))));
        assert!(text.contains(UPDATE_STATUS));
        assert!(text.ends_with(&format!("Releases: {RELEASES_URL}")));
    }

    #[test]
    fn document_theme_and_view_are_parsed_together() {
        let LaunchRequest::Run(options) =
            parse(&["--theme", "light", "--view", "markdown", "guide.md"])
                .expect("valid launch arguments should parse")
        else {
            panic!("the arguments should launch the application");
        };

        assert_eq!(options.theme, Some(AppTheme::Light));
        assert_eq!(options.view, Some(DocumentView::Markdown));
        assert_eq!(options.initial_path, Some(PathBuf::from("guide.md")));
    }

    #[test]
    fn specialty_themes_are_available_from_the_command_line() {
        for (value, expected) in [
            ("green", AppTheme::GreenScreen),
            ("amber", AppTheme::AmberScreen),
        ] {
            let LaunchRequest::Run(options) =
                parse(&["--theme", value]).expect("specialty theme should parse")
            else {
                panic!("the arguments should launch the application");
            };
            assert_eq!(options.theme, Some(expected));
        }
    }

    #[test]
    fn update_command_opens_the_in_app_update_status() {
        let LaunchRequest::Run(options) = parse(&["update"]).expect("update should parse") else {
            panic!("update should launch the application");
        };

        assert!(options.show_updates);
        assert!(options.initial_path.is_none());
    }

    #[test]
    fn invalid_values_and_extra_paths_are_rejected() {
        assert!(parse(&["--theme", "blue"]).is_err());
        assert!(parse(&["--view", "preview"]).is_err());
        assert!(parse(&["first.txt", "second.txt"]).is_err());
        assert!(parse(&["update", "note.md"]).is_err());
    }

    #[test]
    fn invalid_values_cannot_inject_terminal_control_characters() {
        for arguments in [
            ["--theme", "bad\n\u{1b}[31m"],
            ["--view", "bad\r\u{7}"],
            ["-bad\n\u{1b}[2J", ""],
        ] {
            let arguments = if arguments[1].is_empty() {
                &arguments[..1]
            } else {
                &arguments[..]
            };
            let error = parse(arguments).expect_err("control-bearing values must be rejected");

            assert!(!error.contains(['\n', '\r', '\u{1b}', '\u{7}']));
            assert!(error.contains('\\'));
        }
        assert!(
            parse(&["--theme", "grün"])
                .expect_err("an unknown Unicode theme must be rejected")
                .contains("grün")
        );
    }

    #[test]
    fn option_values_are_case_insensitive() {
        let LaunchRequest::Run(options) = parse(&["--theme", "LIGHT", "--view", "Markdown"])
            .expect("shouted option values should parse")
        else {
            panic!("the arguments should launch the application");
        };

        assert_eq!(options.theme, Some(AppTheme::Light));
        assert_eq!(options.view, Some(DocumentView::Markdown));
    }

    #[test]
    fn update_explains_itself_instead_of_rejecting_help() {
        assert!(matches!(
            parse(&["update", "--help"]),
            Ok(LaunchRequest::Help)
        ));
        assert!(matches!(parse(&["update", "-h"]), Ok(LaunchRequest::Help)));
        assert_eq!(
            parse(&["update", "--check"]),
            Ok(LaunchRequest::UpdateCheck)
        );
        assert_eq!(
            parse(&["update", "--install"]),
            Ok(LaunchRequest::UpdateInstall)
        );
        assert!(parse(&["update", "note.md"]).is_err());

        let mut cancelled_out = Vec::new();
        assert!(
            !confirm_update_prompt(
                &mut std::io::Cursor::new("n\n"),
                &mut cancelled_out,
                "0.1.0-beta.2.3",
                "noter.zip"
            )
            .expect("prompt succeeds")
        );
        let mut accepted_out = Vec::new();
        assert!(
            confirm_update_prompt(
                &mut std::io::Cursor::new("yes\n"),
                &mut accepted_out,
                "0.1.0-beta.2.3",
                "noter.zip"
            )
            .expect("prompt succeeds")
        );
        let mut bounded_out = Vec::new();
        let oversized = "y".repeat(4096);
        assert!(
            !confirm_update_prompt(
                &mut std::io::Cursor::new(oversized),
                &mut bounded_out,
                "0.1.0-beta.2.4",
                "noter.zip"
            )
            .expect("oversized line is bounded without error")
        );
    }

    #[test]
    fn a_readable_file_argument_is_accepted() {
        let directory = tempfile::tempdir().expect("a temporary directory should be available");
        let path = directory.path().join("notes.md");
        std::fs::write(&path, "# notes\n").expect("the fixture should be writable");

        assert_eq!(check_document_argument(&path), Ok(()));
    }

    #[test]
    fn content_validation_remains_deferred_to_the_gui_loader() {
        let directory = tempfile::tempdir().expect("a temporary directory should be available");
        let path = directory.path().join("invalid-utf8.txt");
        std::fs::write(&path, [0xff]).expect("the fixture should be writable");

        assert_eq!(check_document_argument(&path), Ok(()));
    }

    #[test]
    fn a_missing_file_argument_fails_closed_with_its_path() {
        let directory = tempfile::tempdir().expect("a temporary directory should be available");
        let path = directory.path().join("does-not-exist.md");

        let error = check_document_argument(&path).expect_err("a missing path must be refused");

        assert!(error.starts_with("cannot open `"));
        assert!(error.contains(": no such file."));
        assert!(
            error.contains("start noter without a file and use Save As, or create the file first")
        );
        assert!(error.contains("does-not-exist.md"));
        assert_eq!(error.lines().count(), 1);
    }

    #[test]
    fn a_directory_argument_fails_closed() {
        let directory = tempfile::tempdir().expect("a temporary directory should be available");

        let error =
            check_document_argument(directory.path()).expect_err("a directory must be refused");

        assert!(error.ends_with(": path is a directory"));
    }

    #[cfg(unix)]
    #[test]
    fn a_final_symlink_argument_fails_before_gui_launch() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().expect("a temporary directory should be available");
        let target = directory.path().join("target.txt");
        let link = directory.path().join("link.txt");
        std::fs::write(&target, "target").expect("the target should be writable");
        symlink(&target, &link).expect("the symlink fixture should be creatable");

        let error = check_document_argument(&link).expect_err("a final symlink must be refused");

        assert!(error.ends_with(": path is a symbolic link or reparse point"));
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_argument_is_rejected_without_opening_it() {
        use std::process::Command;

        let directory = tempfile::tempdir().expect("a temporary directory should be available");
        let path = directory.path().join("notes.pipe");
        let status = Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("the POSIX mkfifo utility should be available");
        assert!(status.success(), "the FIFO fixture should be creatable");

        let error = check_document_argument(&path).expect_err("a FIFO must be refused");

        assert!(error.ends_with(": path is not a supported regular file"));
    }

    #[cfg(windows)]
    #[test]
    fn a_final_symlink_argument_fails_before_gui_launch() {
        use std::os::windows::fs::symlink_file;

        const ERROR_PRIVILEGE_NOT_HELD: i32 = 1_314;

        let directory = tempfile::tempdir().expect("a temporary directory should be available");
        let target = directory.path().join("target.txt");
        let link = directory.path().join("link.txt");
        std::fs::write(&target, "target").expect("the target should be writable");
        if let Err(error) = symlink_file(&target, &link) {
            if error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) {
                return;
            }
            panic!("the symlink fixture should be creatable: {error}");
        }

        let error = check_document_argument(&link).expect_err("a final symlink must be refused");

        assert!(error.ends_with(": path is a symbolic link or reparse point"));
    }

    #[test]
    fn reported_paths_cannot_inject_terminal_control_characters() {
        let escaped = escaped_cli_path(Path::new("notes\n\u{1b}[31m.md"));

        assert!(!escaped.contains(['\n', '\u{1b}']));
        assert!(escaped.contains("\\n"));
        // Ordinary separators stay readable rather than doubled.
        assert_eq!(escaped_cli_path(Path::new("a/b c.md")), "a/b c.md");
    }

    #[test]
    fn help_and_version_exit_without_opening_a_window() {
        assert!(matches!(parse(&["--help"]), Ok(LaunchRequest::Help)));
        assert!(matches!(parse(&["--version"]), Ok(LaunchRequest::Version)));
    }

    #[test]
    fn closed_cli_output_does_not_panic() {
        write_line(ClosedOutput, concat!("noter ", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn option_terminator_allows_paths_that_start_with_a_dash() {
        let LaunchRequest::Run(options) =
            parse(&["--", "-meeting-notes.md"]).expect("the escaped path should parse")
        else {
            panic!("the escaped path should launch the application");
        };

        assert_eq!(
            options.initial_path,
            Some(PathBuf::from("-meeting-notes.md"))
        );
    }

    #[cfg(unix)]
    fn non_unicode_path() -> OsString {
        use std::os::unix::ffi::OsStringExt;

        OsString::from_vec(b"notes-\xff.md".to_vec())
    }

    #[cfg(windows)]
    fn non_unicode_path() -> OsString {
        use std::os::windows::ffi::OsStringExt;

        OsString::from_wide(&[
            u16::from(b'n'),
            u16::from(b'o'),
            u16::from(b't'),
            u16::from(b'e'),
            0xd800,
        ])
    }

    #[test]
    fn document_paths_preserve_non_unicode_operating_system_values() {
        let path = non_unicode_path();
        let LaunchRequest::Run(options) =
            parse_launch_request([path.clone()]).expect("an OS-native path should parse")
        else {
            panic!("the path should launch the application");
        };

        assert_eq!(options.initial_path, Some(PathBuf::from(path)));
    }

    #[test]
    fn non_unicode_option_values_return_controlled_errors() {
        let error = parse_launch_request([OsString::from("--theme"), non_unicode_path()])
            .expect_err("theme values must be Unicode");

        assert_eq!(error, "`--theme` value must be valid Unicode");
    }

    #[cfg(feature = "screenshot-qa")]
    #[test]
    fn idle_screenshot_is_an_explicit_test_only_capture_mode() {
        assert!(parse(&["--screenshot-idle"]).is_err());
        let LaunchRequest::Run(options) = parse(&[
            "--theme",
            "green",
            "--screenshot",
            "idle.png",
            "--screenshot-idle",
        ])
        .expect("complete idle screenshot arguments should parse") else {
            panic!("the capture arguments should launch the application");
        };

        assert_eq!(options.theme, Some(AppTheme::GreenScreen));
        assert_eq!(options.screenshot_path, Some(PathBuf::from("idle.png")));
        assert!(options.screenshot_idle);
    }
}
