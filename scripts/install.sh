#!/bin/sh
# Installs Noter on macOS or Linux.
#
# From a checkout, this builds and installs the locked source with Cargo.
# Elsewhere, or with --binary, it downloads a release archive, verifies its
# SHA-256 sidecar, and installs the binary. Everything runs from main, so a
# download of this script that stops partway executes nothing.
set -eu

usage() {
    cat <<'EOF'
Usage: sh install.sh [OPTIONS]

Options:
  --version VERSION  Install the specified release version
                     (default: the newest release, including prereleases)
  --root PATH        Install into PATH/bin
  --binary           Download a release even when run from a checkout
  --from-source      Build from the checkout that contains this script
  --source PATH      Build from the checkout at PATH
  --uninstall        Remove the installed binary. On Linux, also remove the
                     desktop entry and icon when they belong to that binary
  --check            Validate the plan without installing
  -h, --help         Show this help
EOF
}

# Only filter display text. Paths passed to the filesystem keep their bytes.
display_line() {
    message=$(printf "$@" | LC_ALL=C tr '[:cntrl:]' '?')
    # Keep UTF-8 names readable when the system can validate them. The
    # remaining patterns match C1, bidi controls and line separators from
    # noter-platform's terminal_text.rs, encoded as UTF-8 in the C locale.
    if command -v iconv >/dev/null 2>&1 &&
        validated=$(printf '%s' "$message" | iconv -f UTF-8 -t UTF-8 2>/dev/null); then
        printf '%s\n' "$validated" | LC_ALL=C sed \
            -e "$(printf 's/\302[\200-\237]/?/g')" \
            -e "$(printf 's/\330\234/?/g')" \
            -e "$(printf 's/\342\200[\216\217\250-\256]/?/g')" \
            -e "$(printf 's/\342\201[\246-\257]/?/g')"
    else
        printf '%s' "$message" | LC_ALL=C tr -c '[:print:]' '?'
        printf '\n'
    fi
}

fail() {
    display_line 'noter installer: %s' "$*" >&2
    exit 1
}

# Command substitution strips trailing newlines and could silently select
# a different directory. Check the raw argument and the physical path first.
check_path_spelling() {
    case "$1" in
        *'
'*) fail "Paths cannot contain line breaks. Linux launcher paths cannot contain control characters or '='." ;;
    esac
}

physical_directory() (
    CDPATH='' cd -P -- "$1" 2>/dev/null || exit 1
    check_path_spelling "$PWD" || exit 1
    printf '%s\n' "$PWD"
)

absolute() {
    check_path_spelling "$1"
    case "$1" in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s/%s\n' "$invocation_dir" "$1" ;;
    esac
}

# Validates that a release tag is a safe SemVer tag (`vX.Y.Z` or
# `vX.Y.Z-prerelease`) with no path traversal, query, fragment, or control bytes.
validate_release_tag() {
    candidate=$1
    if [ "${#candidate}" -gt 64 ]; then
        fail "invalid release version '$candidate'."
    fi
    case "$candidate" in
        '' | *..* | *[![:alnum:].-]*)
            fail "invalid release version '$candidate'."
            ;;
    esac
    if ! printf '%s\n' "$candidate" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'; then
        fail "invalid release version '$candidate'."
    fi
}

# Prints the newest release tag, prereleases included. GitHub's
# releases/latest skips prereleases, so it cannot find one here.
newest_release_tag() {
    releases=$(download_to_stdout "https://api.github.com/repos/$repo/releases?per_page=1") ||
        fail "could not ask GitHub for the newest release. GitHub limits anonymous requests; wait, or pass --version VERSION for a known release."
    printf '%s\n' "$releases" |
        sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' |
        head -n 1
}

download_to_stdout() {
    if command -v curl >/dev/null 2>&1; then
        curl -q --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL "$1"
    elif command -v wget >/dev/null 2>&1; then
        wget --no-config --https-only -qO- "$1"
    else
        fail "curl or wget is required to download Noter."
    fi
}

download_to_file() {
    download_to_stdout "$1" >"$2" || fail "could not download $1"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "sha256sum or shasum is required to verify the download."
    fi
}

path_hint() {
    case ":${PATH:-}:" in
        *":$1:"*) ;;
        *) display_line "Add %s to PATH to run noter by name." "$1" ;;
    esac
}

# A private stage is only private if no other user can replace its directory
# or an ancestor while the installer copies and executes it. Check the
# requested spelling before resolving links as well as the resolved path.
refuse_directory() {
    fail "install directory '$1' $2. Choose a private $3."
}

trusted_install_directory() (
    hint=$2
    current_uid=$(id -u)
    platform=$(uname -s)
    directory=$1
    while :; do
        case "$platform" in
            Darwin) metadata=$(stat -L -f '%u %Lp' "$directory" 2>/dev/null) || refuse_directory "$directory" "cannot be inspected" "$hint" ;;
            *) metadata=$(stat -L -c '%u %a' "$directory" 2>/dev/null) || refuse_directory "$directory" "cannot be inspected" "$hint" ;;
        esac
        set -- $metadata
        owner=$1
        mode=$2
        case "$owner:$mode" in
            *[!0-9:]* | :* | *:) refuse_directory "$directory" "cannot be inspected" "$hint" ;;
        esac
        [ "$owner" = "$current_uid" ] || [ "$owner" = 0 ] ||
            refuse_directory "$directory" "is owned by another user" "$hint"
        if [ "$platform" = Darwin ]; then
            listing=$(LC_ALL=C ls -Llde "$directory" 2>/dev/null) ||
                refuse_directory "$directory" "cannot be inspected" "$hint"
            acl_entries=$(printf '%s\n' "$listing" | sed '1d')
            if [ -n "$acl_entries" ] &&
                printf '%s\n' "$acl_entries" | grep -v ' deny ' >/dev/null; then
                refuse_directory "$directory" "has an unsupported access control list" "$hint"
            fi
        fi
        # On Linux the stat group bits are the ACL mask, so a named ACL
        # cannot grant write when the group write bit is clear.
        permissions=$((0$mode))
        if [ "$((permissions & 022))" -ne 0 ]; then
            refuse_directory "$directory" "is writable by another user" "$hint"
        fi
        [ "$directory" = / ] && break
        directory=$(dirname -- "$directory")
    done
)

# Check both spellings of the nearest existing ancestor before creating
# anything. The write path repeats this check after a build or download.
check_install_directory() {
    check_path_spelling "$1"
    existing_dir=$1
    case "$existing_dir" in
        /*) ;;
        *) fail "install directories must be absolute. Check HOME or pass --root." ;;
    esac
    while [ ! -e "$existing_dir" ]; do
        [ ! -L "$existing_dir" ] || refuse_directory "$existing_dir" "is a broken symbolic link" "$2"
        existing_dir=$(dirname -- "$existing_dir")
    done
    [ -d "$existing_dir" ] || refuse_directory "$existing_dir" "is not a directory" "$2"
    trusted_install_directory "$existing_dir" "$2"
    physical=$(physical_directory "$existing_dir") ||
        refuse_directory "$existing_dir" "cannot be resolved" "$2"
    if [ "$physical" != "$existing_dir" ]; then
        trusted_install_directory "$physical" "$2"
    fi
    [ -w "$physical" ] && [ -x "$physical" ] ||
        refuse_directory "$physical" "does not allow installation by this user" "$2"
    # Resolve the existing prefix physically, including any parent components
    # after symlinks. Only append ordinary descendants that do not yet exist.
    remaining=${1#"$existing_dir"}
    case "/$remaining/" in
        */../*) refuse_directory "$1" "traverses a missing directory" "$2" ;;
    esac
    resolved_dir=$physical
    if [ -n "$remaining" ]; then
        resolved_dir=${physical%/}/${remaining#/}
    fi
}

check_bin_dir() {
    check_install_directory "$install_root/bin" --root
    bin_dir=$resolved_dir
    assert_regular_destination "$bin_dir/noter" binary
    if [ "$(uname -s)" = Linux ]; then
        desktop_quote "$bin_dir/noter" >/dev/null ||
            fail "Linux launcher executable paths cannot contain control characters or '='. Choose another install root."
    fi
}

prepare_trusted_bin_dir() {
    check_bin_dir
    mkdir -p "$bin_dir"
    bin_dir=$(physical_directory "$bin_dir") ||
        fail "cannot resolve the install directory."
    trusted_install_directory "$bin_dir" --root
    assert_regular_destination "$bin_dir/noter" binary
}

# Reviewable copies live in packaging/linux. These heredocs are the bytes a
# piped --binary install can write, and a test requires the two to match.
desktop_template() {
    cat <<'EOF'
[Desktop Entry]
Type=Application
Name=Noter
GenericName=Text Editor
Comment=Edit plain text and Markdown files
Exec=@EXEC@ %f
Icon=noter
Terminal=false
Categories=Utility;TextEditor;
MimeType=text/markdown;text/x-markdown;text/plain;
StartupWMClass=noter
Keywords=text;markdown;editor;
X-Noter-Installer=true
EOF
}

icon_svg() {
    cat <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <!-- noter-installer -->
  <rect width="128" height="128" rx="28" fill="#1f2124"/>
  <path fill="#e6e8ec" d="M34 96V32h18.5l23 38.2V32H94v64H75.5L52.5 57.8V96H34z"/>
</svg>
EOF
}

# Absolute XDG_DATA_HOME, or $HOME/.local/share. A relative value is refused
# before any desktop file is created. Sets data_home. Not called in $(...).
resolve_linux_data_home() {
    if [ -n "${XDG_DATA_HOME:-}" ]; then
        case "$XDG_DATA_HOME" in
            /*) data_home=$XDG_DATA_HOME ;;
            *) fail "XDG_DATA_HOME must be an absolute path." ;;
        esac
    elif [ -n "${HOME:-}" ]; then
        data_home=$HOME/.local/share
    else
        fail "a data directory could not be determined; set HOME or XDG_DATA_HOME."
    fi
}

prepare_trusted_data_dir() {
    requested=$1
    check_install_directory "$requested" XDG_DATA_HOME
    if [ "$check_only" = true ]; then
        resolved_data_dir=$resolved_dir
        return
    fi
    mkdir -p -- "$resolved_dir"
    resolved_data_dir=$(physical_directory "$resolved_dir") ||
        fail "cannot resolve the desktop install directory."
    trusted_install_directory "$resolved_data_dir" XDG_DATA_HOME
}

# Apply Desktop Entry string escaping after Exec argument escaping. env keeps
# launchers from resolving an executable's literal %% before field expansion.
desktop_quote() {
    case "$1" in
        *'
'* | *=*) return 1 ;;
    esac
    if printf '%s' "$1" | LC_ALL=C grep '[[:cntrl:]]' >/dev/null; then
        return 1
    fi
    escaped=$(printf '%s' "$1" | sed 's/[\\"`$]/\\&/g; s/\\/\\\\/g; s/%/%%/g')
    printf '/usr/bin/env -- "%s"' "$escaped"
}

canonical_installed_binary() {
    bin_dir=$install_root/bin
    if [ -d "$bin_dir" ]; then
        resolved=$(physical_directory "$bin_dir") || resolved=
        if [ -n "$resolved" ]; then
            printf '%s\n' "$resolved/noter"
            return 0
        fi
    fi
    printf '%s\n' "$install_root/bin/noter"
}

assert_regular_destination() {
    path=$1
    label=$2
    if [ -L "$path" ] || { [ -e "$path" ] && [ ! -f "$path" ]; }; then
        fail "the $label destination is not a regular file: '$path'."
    fi
}

write_desktop_entry() {
    stage=$1
    quoted=$2
    template=$(mktemp "${TMPDIR:-/tmp}/noter-desktop.XXXXXXXX") || return 1
    desktop_template >"$template" || {
        rm -f "$template"
        return 1
    }
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in
            'Exec=@EXEC@ %f') printf 'Exec=%s %%f\n' "$quoted" || {
                rm -f "$template"
                return 1
            } ;;
            *) printf '%s\n' "$line" || {
                rm -f "$template"
                return 1
            } ;;
        esac
    done <"$template" >"$stage"
    status=$?
    rm -f "$template"
    return "$status"
}

refresh_desktop_database() {
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$1" >/dev/null 2>&1 || true
    fi
}

# Installs the Linux desktop entry and icon for one absolute binary path.
# No-op on other operating systems. --check prints the paths and creates nothing.
install_linux_desktop() {
    binary=$1
    [ "$(uname -s)" = Linux ] || return 0
    resolve_linux_data_home
    apps_dir=$data_home/applications
    icon_dir=$data_home/icons/hicolor/scalable/apps
    prepare_trusted_data_dir "$apps_dir"
    apps_dir=$resolved_data_dir
    prepare_trusted_data_dir "$icon_dir"
    icon_dir=$resolved_data_dir
    desktop_path=$apps_dir/noter.desktop
    icon_path=$icon_dir/noter.svg
    assert_regular_destination "$desktop_path" "desktop entry"
    assert_regular_destination "$icon_path" "icon"

    quoted=$(desktop_quote "$binary") || fail "Linux launcher executable paths cannot contain control characters or '='. Choose another install root."
    if [ "$check_only" = true ]; then
        display_line "Would install desktop entry '%s'." "$desktop_path"
        display_line "Would install icon '%s'." "$icon_path"
        return 0
    fi
    stage=$(mktemp "$apps_dir/.noter.desktop.XXXXXXXX") ||
        fail "cannot reserve a desktop entry stage."
    if ! write_desktop_entry "$stage" "$quoted"; then
        rm -f "$stage"
        fail "cannot write the desktop entry."
    fi
    if ! grep -q '^X-Noter-Installer=true$' "$stage"; then
        rm -f "$stage"
        fail "desktop entry is incomplete."
    fi
    if grep -q '@EXEC@' "$stage"; then
        rm -f "$stage"
        fail "desktop entry is incomplete."
    fi
    chmod 644 "$stage" || {
        rm -f "$stage"
        fail "cannot set desktop entry permissions."
    }
    mv -f "$stage" "$desktop_path" || fail "cannot install the desktop entry."

    icon_stage=$(mktemp "$icon_dir/.noter.icon.XXXXXXXX") ||
        fail "cannot reserve an icon stage."
    if ! icon_svg >"$icon_stage"; then
        rm -f "$icon_stage"
        fail "cannot write the icon."
    fi
    grep -q 'noter-installer' "$icon_stage" || {
        rm -f "$icon_stage"
        fail "icon is incomplete."
    }
    chmod 644 "$icon_stage" || {
        rm -f "$icon_stage"
        fail "cannot set icon permissions."
    }
    mv -f "$icon_stage" "$icon_path" || fail "cannot install the icon."
    refresh_desktop_database "$apps_dir"
    display_line "Installed icon '%s'." "$icon_path"
    display_line "Installed desktop entry '%s'." "$desktop_path"
}

# Removes the desktop entry only when it is a regular file, carries the
# installer marker, and its Exec path is this install. Remove the marked icon
# only with that launcher, preserving another install root's shared icon.
remove_linux_desktop() {
    [ "$(uname -s)" = Linux ] || return 0
    resolve_linux_data_home
    desktop_path=$data_home/applications/noter.desktop
    icon_path=$data_home/icons/hicolor/scalable/apps/noter.svg
    expected=$(canonical_installed_binary)
    if [ "$check_only" = true ]; then
        display_line "Would remove desktop entry '%s' when it belongs to '%s'." "$desktop_path" "$expected"
        display_line "Would remove icon '%s' when it belongs to this install." "$icon_path"
        return 0
    fi
    owned_launcher=false
    quoted=$(desktop_quote "$expected") || return 0
    if [ ! -L "$desktop_path" ] && [ -f "$desktop_path" ] &&
        grep -q '^X-Noter-Installer=true$' "$desktop_path"; then
        legacy_quoted=${quoted#'/usr/bin/env -- '}
        # Accept ordinary launchers from the previous installer too.
        if grep -Fxq -- "Exec=$quoted %f" "$desktop_path" ||
            grep -Fxq -- "Exec=$legacy_quoted" "$desktop_path"; then
            rm -f -- "$desktop_path"
            owned_launcher=true
            display_line "Removed desktop entry '%s'." "$desktop_path"
            refresh_desktop_database "$(dirname -- "$desktop_path")"
        fi
    fi
    if [ "$owned_launcher" = true ] && [ ! -L "$icon_path" ] && [ -f "$icon_path" ] &&
        grep -q 'noter-installer' "$icon_path"; then
        rm -f -- "$icon_path"
        display_line "Removed icon '%s'." "$icon_path"
    fi
}

install_from_source() {
    manifest=$source_dir/Cargo.toml
    [ -f "$manifest" ] || fail "Noter source manifest not found at '$manifest'."
    command -v cargo >/dev/null 2>&1 ||
        fail "Cargo is required. Install the Rust toolchain from https://rustup.rs, then retry."

    metadata=$(cd "$source_dir" && cargo metadata --locked --no-deps --format-version 1 --manifest-path "$manifest")
    case "$metadata" in
        *'"name":"noter"'*) ;;
        *) fail "the workspace at '$source_dir' does not contain the Noter package." ;;
    esac
    expected_version=$(printf '%s\n' "$metadata" | sed -n 's/.*"name":"noter","version":"\([^"]*\)".*/\1/p')
    [ -n "$expected_version" ] || fail "Cargo metadata did not contain the Noter package version."

    if [ "$check_only" = true ]; then
        display_line "Validated Noter %s at '%s'." "$expected_version" "$source_dir"
        install_linux_desktop "$bin_dir/noter"
        return
    fi

    build_root=$(mktemp -d "${TMPDIR:-/tmp}/noter-source.XXXXXX") ||
        fail "cannot reserve a private source build root."
    stage_dir=
    trap 'rm -rf "$build_root"; if [ -n "$stage_dir" ]; then rm -rf "$stage_dir"; fi' EXIT HUP INT TERM
    (cd "$source_dir" && cargo install --path "$source_dir" --locked --force --root "$build_root")

    built_binary=$build_root/bin/noter
    [ -x "$built_binary" ] || fail "Cargo reported success, but the staged Noter binary was not found."
    prepare_trusted_bin_dir
    stage_dir=$(mktemp -d "$bin_dir/.noter.install.XXXXXXXX") ||
        fail "cannot reserve a private install stage."
    cp "$built_binary" "$stage_dir/noter"
    chmod 755 "$stage_dir/noter"

    [ "$("$stage_dir/noter" --version)" = "noter $expected_version" ] ||
        fail "the staged executable did not report the expected Noter version $expected_version."

    invalid_stdout=$build_root/invalid.stdout
    invalid_stderr=$build_root/invalid.stderr
    if "$stage_dir/noter" --theme invalid >"$invalid_stdout" 2>"$invalid_stderr"; then
        invalid_status=0
    else
        invalid_status=$?
    fi
    [ "$invalid_status" -eq 2 ] &&
        [ ! -s "$invalid_stdout" ] &&
        grep -F 'unknown theme `invalid`; expected system, light, dark, green, or amber' "$invalid_stderr" >/dev/null &&
        grep -F 'Try `noter --help`.' "$invalid_stderr" >/dev/null ||
        fail "the staged executable did not preserve the release command-line error contract."
    [ ! -d "$bin_dir/noter" ] || fail "the install destination is a directory."
    mv -f "$stage_dir/noter" "$bin_dir/noter"
    installed_binary=$bin_dir/noter
    display_line "Installed Noter %s at '%s'." "$expected_version" "$installed_binary"
    path_hint "$bin_dir"
    install_linux_desktop "$installed_binary"
}

install_from_release() {
    os=$(uname -s)
    arch=$(uname -m)
    case "$os" in
        Darwin)
            case "$arch" in
                arm64 | aarch64) target=aarch64-apple-darwin ;;
                x86_64) target=x86_64-apple-darwin ;;
                *) fail "unsupported architecture $arch on macOS." ;;
            esac
            ;;
        Linux)
            case "$arch" in
                x86_64) target=x86_64-unknown-linux-gnu ;;
                *) fail "no release is published for $arch on Linux yet; use --from-source." ;;
            esac
            ;;
        *) fail "unsupported operating system $os." ;;
    esac

    if [ "$version" = latest ]; then
        tag=$(newest_release_tag)
        [ -n "$tag" ] || fail "could not find a published release."
    else
        case "$version" in
            v*) tag=$version ;;
            *) tag=v$version ;;
        esac
    fi
    validate_release_tag "$tag"
    archive=noter-$target.tar.xz
    archive_url=https://github.com/$repo/releases/download/$tag/$archive

    if [ "$check_only" = true ]; then
        printf "Validated release %s for %s from %s.\n" "$tag" "$target" "$archive_url"
        install_linux_desktop "$bin_dir/noter"
        return
    fi

    command -v tar >/dev/null 2>&1 || fail "tar is required to unpack the release."
    command -v xz >/dev/null 2>&1 || fail "xz is required to unpack the release; install xz-utils or xz."

    cli_temp_dir=$(mktemp -d "${TMPDIR:-/tmp}/noter-install.XXXXXX")
    stage_dir=
    trap 'rm -rf "$cli_temp_dir"; if [ -n "$stage_dir" ]; then rm -rf "$stage_dir"; fi' EXIT HUP INT TERM

    printf "Downloading Noter %s for %s...\n" "$tag" "$target"
    download_to_file "$archive_url" "$cli_temp_dir/$archive"
    download_to_file "$archive_url.sha256" "$cli_temp_dir/$archive.sha256"

    # The sidecar comes from the same release, so this proves the archive
    # arrived intact, not who built it. INSTALLATION.md shows how to verify
    # the GitHub build attestation as well.
    expected_hash=$(awk -v expected="$archive" '
        {
            sub(/\r$/, "", $0)
            if ($0 ~ /^[[:space:]]*$/) next
            entries++
            if (entries > 1 || NF < 1 || NF > 2) exit 2
            if (NF == 2) {
                file = $2
                sub(/^\*/, "", file)
                if (file != expected) exit 2
            }
            digest = tolower($1)
        }
        END {
            if (entries != 1) exit 2
            print digest
        }
    ' "$cli_temp_dir/$archive.sha256") || fail "invalid checksum sidecar for $archive."
    case "$expected_hash" in
        ""|*[![:xdigit:]]*) fail "invalid checksum sidecar for $archive." ;;
    esac
    [ "${#expected_hash}" -eq 64 ] || fail "invalid checksum sidecar for $archive."
    actual_hash=$(sha256_of "$cli_temp_dir/$archive" | tr '[:upper:]' '[:lower:]')
    [ "$expected_hash" = "$actual_hash" ] ||
        fail "checksum mismatch for $archive: expected $expected_hash, got $actual_hash."

    tar -xJf "$cli_temp_dir/$archive" -C "$cli_temp_dir"
    found_binary=$(find "$cli_temp_dir" -type f -name noter | head -n 1)
    [ -n "$found_binary" ] || fail "the release archive did not contain the noter binary."

    prepare_trusted_bin_dir
    # Stage beside the destination and rename, so the install is atomic and a
    # running copy keeps its file until it exits.
    stage_dir=$(mktemp -d "$bin_dir/.noter.install.XXXXXXXX") ||
        fail "cannot reserve a private install stage."
    staged=$stage_dir/noter
    cp "$found_binary" "$staged"
    chmod 755 "$staged"
    staged_version=$("$staged" --version) || {
        fail "the downloaded binary did not run on this system."
    }
    [ "$staged_version" = "noter ${tag#v}" ] || {
        fail "the downloaded binary reported '$staged_version', expected 'noter ${tag#v}'."
    }
    [ ! -d "$bin_dir/noter" ] || fail "the install destination is a directory."
    mv -f "$staged" "$bin_dir/noter"
    display_line "Installed %s at '%s'." "$staged_version" "$bin_dir/noter"
    path_hint "$bin_dir"
    install_linux_desktop "$bin_dir/noter"
}

main() {
    repo=blisspixel/noter
    invocation_dir=$(physical_directory .)
    install_root=
    check_only=false
    mode=auto
    uninstall=false
    version=latest
    source_dir=

    while [ "$#" -gt 0 ]; do
        case "$1" in
            --source)
                [ "$#" -ge 2 ] || fail "--source requires a path"
                source_dir=$(physical_directory "$2") ||
                    fail "--source path '$2' is not a directory."
                mode=source
                shift 2
                ;;
            --root)
                [ "$#" -ge 2 ] || fail "--root requires a path"
                install_root=$(absolute "$2")
                shift 2
                ;;
            --version)
                [ "$#" -ge 2 ] || fail "--version requires a version"
                version=$2
                shift 2
                ;;
            --binary) mode=binary; shift ;;
            --from-source) mode=source; shift ;;
            --uninstall) uninstall=true; shift ;;
            --check) check_only=true; shift ;;
            -h | --help) usage; return ;;
            *) usage >&2; exit 2 ;;
        esac
    done

    # This script lives in scripts/ of a checkout only when it runs from a
    # file there. Piped into sh, $0 is the shell, and no checkout is assumed.
    if [ -z "$source_dir" ] && [ -f "$0" ]; then
        check_path_spelling "$0"
        candidate=$(physical_directory "$(dirname -- "$0")/..")
        if grep -q '^name = "noter"$' "$candidate/Cargo.toml" 2>/dev/null; then
            source_dir=$candidate
        fi
    fi
    if [ "$mode" = auto ]; then
        if [ -n "$source_dir" ]; then mode=source; else mode=binary; fi
    fi
    [ "$mode" = binary ] || [ -n "$source_dir" ] ||
        fail "--from-source needs a checkout; run the script from one or pass --source PATH."
    [ "$mode" = binary ] || [ "$version" = latest ] ||
        fail "--version selects a release download; add --binary, or omit --version to build this checkout."

    if [ -n "${CARGO_HOME:-}" ]; then
        CARGO_HOME=$(absolute "$CARGO_HOME")
        export CARGO_HOME
    fi
    if [ -z "$install_root" ]; then
        if [ -n "${CARGO_INSTALL_ROOT:-}" ]; then
            install_root=$(absolute "$CARGO_INSTALL_ROOT")
        elif [ "$mode" = source ] && [ -n "${CARGO_HOME:-}" ]; then
            install_root=$CARGO_HOME
        elif [ -n "${HOME:-}" ]; then
            case "$HOME" in
                /*) ;;
                *) fail "HOME must be an absolute path. Pass --root to choose an install directory." ;;
            esac
            if [ "$mode" = source ]; then
                install_root=$HOME/.cargo
            else
                install_root=$HOME/.local
            fi
        else
            fail "an installation root could not be determined; pass --root."
        fi
    fi

    if [ "$uninstall" = true ]; then
        target_binary=$install_root/bin/noter
        if [ "$check_only" = true ]; then
            display_line "Would remove '%s'." "$target_binary"
        elif [ -e "$target_binary" ]; then
            rm -f "$target_binary"
            display_line "Removed '%s'. Documents, settings, and private recovery records were not touched." "$target_binary"
        else
            display_line "No Noter binary at '%s'." "$target_binary"
        fi
        printf "Recovery locations and removal guidance: https://github.com/blisspixel/noter/blob/main/docs/INSTALLATION.md#uninstall-a-source-build\n"
        remove_linux_desktop
        return
    fi

    check_bin_dir
    if [ "$check_only" = true ]; then
        display_line "Would install binary '%s'." "$bin_dir/noter"
    fi
    if [ "$mode" = source ]; then
        install_from_source
    else
        install_from_release
    fi
}

main "$@"
