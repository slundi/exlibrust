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
    cargo build --workspace

# Run the project
run *args:
    cargo run -p exlibrust-tui -- {{args}}

# Watch for changes and run (requires cargo-watch)
watch:
    cargo watch -x run

# --- Quality Control ---

# Run all tests
test:
    cargo nextest run --workspace --all-features
    cargo test --workspace --all-features --doc

# Run a full health check (Vulnerabilities, Unmaintained crates, Licenses, Unused Deps)
health-check:
    cargo deny check
    cargo machete

# Report direct dependencies with a newer release available (informational, never fails)
outdated:
    cargo outdated --root-deps-only --exit-code 0

# Run clippy with strict warnings
lint:
    cargo clippy --workspace --all-targets --all-features -- -D warnings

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
    cargo llvm-cov --workspace --all-features --lcov --output-path lcov.info

# Check that overall line coverage meets the 85% threshold
# BASE is accepted for interface compatibility with CI (e.g.: just coverage-check master)
[doc("Check that overall line coverage meets the 85% threshold")]
coverage-check BASE="master":
    cargo llvm-cov --workspace --all-features --lcov --output-path lcov.info
    cargo llvm-cov report --fail-under-lines 85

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
