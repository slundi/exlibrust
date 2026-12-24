# --- Release settings (used by release.just) ---
binary_name := "exlibrust" # main binary (crates/tui)
owner := "slundi"

# Prefix of the release archives and image name
release_name := binary_name

# Binaries shipped in every archive (workspaces: list all of them)
binaries := binary_name

# Cargo packages packaged as .deb ("" = no .deb)
deb_packages := "exlibrust-tui"

# Arguments each binary is run with to smoke-test it ("" = don't run)
smoke_args := "--version"

# Codeberg release config (publishing needs CODEBERG_TOKEN)
codeberg_api := "https://codeberg.org/api/v1"
codeberg_repo := owner + "/exlibrust"

# GitHub release config (publishing needs `gh auth login` and a `Github` remote)
github_repo := owner + "/exlibrust"

# Remotes a release tag is pushed to (origin = Codeberg)
release_remotes := "origin Github"

# Targets cross-built locally via `cargo zigbuild` for releases (zig is the C
# compiler + linker for every target, no containers needed). Each one must also
# be listed in `releaseToolchain` in flake.nix. Darwin targets can't be
# cross-built from Linux, nor Windows with CBR (unrar_sys's build script tests
# the host, not the target, and leaves out UnRAR's Windows code): run the manual
# GitHub release workflow, which builds macOS and x86_64-pc-windows-msvc.
release_targets := "x86_64-unknown-linux-musl aarch64-unknown-linux-musl i686-unknown-linux-musl armv7-unknown-linux-musleabihf arm-unknown-linux-musleabihf"

# Linux targets also packaged as .deb. ARMv6 (arm-unknown-linux-musleabihf) is
# left out: its .deb would clash with the armv7 one (both are Debian `armhf`).
deb_targets := "x86_64-unknown-linux-musl aarch64-unknown-linux-musl i686-unknown-linux-musl armv7-unknown-linux-musleabihf"

# Docker Hub image ("" = no image; publishing needs `podman login docker.io`).
# Image names must be lowercase.
docker_image := "" # interactive TUI: no container image

# Image platforms as `docker-platform=rust-target`. Each target must also be in
# `release_targets`. linux/386 is left out: distroless has no 386 base image.
docker_platforms := "linux/amd64=x86_64-unknown-linux-musl linux/arm64=aarch64-unknown-linux-musl linux/arm/v7=armv7-unknown-linux-musleabihf"

# --- Development ---

# Build the project in debug mode
build:
    cargo build

# Run the project
run *args:
    cargo run -p exlibrust-tui -- {{args}}

# Watch for changes and run (requires cargo-watch)
watch:
    cargo watch -x run

# --- Quality Control ---

# Run all tests
test:
    cargo nextest run --all-features
    cargo test --all-features --doc

# Run a full health check (Vulnerabilities, Unmaintained crates, Licenses, Unused Deps)
health-check:
    cargo deny check
    cargo machete

# Report direct dependencies with a newer release available (informational, never fails)
outdated:
    cargo outdated --root-deps-only --exit-code 0

# Run clippy with strict warnings
lint:
    cargo clippy --all-targets --all-features -- -D warnings

# Format all code
fmt:
    cargo fmt --all
    dprint fmt
    find . -name '*.nix' -not -path './target/*' | xargs --no-run-if-empty nixfmt
    yamlfmt -exclude "target/**" .

# Evaluate the NixOS module tests (nix/module-tests.nix); fails on any failed test
test-nix:
    nix eval ".#checks.$(nix eval --impure --raw --expr builtins.currentSystem).nixos-module.summary"

# Run all pre-commit hooks manually on all files
check:
    prek run --all-files

# Force update hooks
update-hooks:
    prek autoupdate

# Run gitleaks to scan for secrets
scan-secrets:
    gitleaks detect --verbose --redact

# Generate lcov.info for editor coverage display (vscode-coverage-gutters)
coverage:
    cargo llvm-cov --all-features --lcov --output-path lcov.info

# Check that overall line coverage meets the 85% threshold
# BASE is accepted for interface compatibility with CI (e.g.: just coverage-check master)
[doc("Check that overall line coverage meets the 85% threshold")]
coverage-check BASE="master":
    cargo llvm-cov --all-features --lcov --output-path lcov.info
    cargo llvm-cov report --fail-under-lines 85

# --- GUI (crates/gui: Tauri 2 + Svelte) ---
# The GUI needs WebKitGTK, node and cargo-tauri: these recipes enter
# `nix develop .#gui` on their own unless already inside it. The recipes above
# (build, test, lint, coverage) leave the GUI out (workspace default-members).

gui_shell := if env("IN_NIX_GUI_SHELL", "") == "1" { "" } else { "nix develop " + justfile_directory() + "#gui --command" }

# Install the front-end's npm packages exactly as locked
[working-directory('crates/gui/ui')]
gui-install:
    {{ gui_shell }} npm ci

# Run the GUI with live reload (Vite dev server + debug build)
[working-directory('crates/gui')]
gui: gui-install
    {{ gui_shell }} cargo tauri dev

# Build the GUI release binary with the front-end embedded (packages: see
# the manual release workflow, .github/workflows/release.yaml)
[working-directory('crates/gui')]
[doc("Build the GUI release binary with the front-end embedded (no packages)")]
gui-build: gui-install
    {{ gui_shell }} cargo tauri build --no-bundle

# Clippy on the GUI crate, then type-check the front-end (svelte-check)
gui-lint: gui-install
    {{ gui_shell }} cargo clippy -p exlibrust-gui --all-targets --all-features -- -D warnings
    cd crates/gui/ui && {{ gui_shell }} npm run check

# Run the GUI tests (Rust commands over the mock runtime, front-end Vitest), then build the front-end
gui-test: gui-install
    {{ gui_shell }} cargo nextest run -p exlibrust-gui --all-features
    cd crates/gui/ui && {{ gui_shell }} npm test
    cd crates/gui/ui && {{ gui_shell }} npm run build

# npm licences (cargo deny covers the Rust side) and known vulnerabilities
[working-directory('crates/gui/ui')]
gui-health-check: gui-install
    {{ gui_shell }} npm run licences
    {{ gui_shell }} npm audit

# Render the window and package icons from their SVG source (the desktop
# ones only: Tauri also writes Android, iOS and Windows Store icons)
[working-directory('crates/gui')]
gui-icons:
    #!/usr/bin/env bash
    set -euo pipefail
    generated="$(mktemp -d)"
    trap 'rm -rf "$generated"' EXIT
    {{ gui_shell }} cargo tauri icon icons/icon.svg --output "$generated"
    for icon in 32x32.png 128x128.png 128x128@2x.png icon.png icon.icns icon.ico; do
        cp "$generated/$icon" icons/
    done

# End-to-end smoke test (Linux): the GUI, built with its front-end, driven by
# WebKitWebDriver on a virtual X display (xvfb-run, never your session):
# open a library, search it, open a book. Not part of gui-ci.
[doc("End-to-end smoke test of the GUI on a virtual display (xvfb-run)")]
gui-e2e: gui-install
    #!/usr/bin/env bash
    set -euo pipefail
    (cd crates/gui && {{ gui_shell }} cargo tauri build --debug --no-bundle)
    # Copied aside: the test build below rebuilds target/debug/exlibrust-gui
    # without the embedded front-end.
    built="$(mktemp -d)"
    trap 'rm -rf "$built"' EXIT
    cp "${CARGO_TARGET_DIR:-{{ justfile_directory() }}/target}/debug/exlibrust-gui" "$built/"
    export EXLIBRUST_GUI_BINARY="$built/exlibrust-gui"
    {{ gui_shell }} env -u WAYLAND_DISPLAY xvfb-run --auto-servernum --server-args="-screen 0 1280x1024x24" \
        cargo nextest run -p exlibrust-gui --test e2e --run-ignored only

# Every GUI check CI runs
gui-ci: gui-lint gui-test gui-health-check
    @echo "GUI checks passed!"

# --- Cleanup ---

# Clean build artifacts
clean:
    cargo clean

# --- CI ---

# Run the complete CI pipeline (use this when already inside `nix develop`)
ci-all: fmt lint test health-check scan-secrets

# Run the complete CI pipeline via Nix devshell — no docker/podman needed
# Equivalent to what Woodpecker and Forgejo Actions run in containers
[doc("Run the complete CI pipeline via the Nix devshell")]
ci-local:
    nix develop --command just fmt
    nix develop --command just lint
    nix develop --command just test
    nix develop --command just health-check
    nix develop --command just scan-secrets
    @echo "All CI checks passed!"

# Run a quick subset (format + lint + test) — fast feedback loop
ci: fmt lint test
    @echo "Quick checks passed!"

# --- Changelog ---

# Generate or update CHANGELOG.md from conventional commits
changelog:
    git cliff -o CHANGELOG.md
    @echo "CHANGELOG.md updated — commit it before tagging"

# Preview changelog entries for commits not yet in a release
changelog-unreleased:
    git cliff --unreleased


# --- Release ---
# tag, package, deb, package-all, release, docker-* (see release.just)
import 'release.just'
