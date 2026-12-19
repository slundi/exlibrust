# Release recipes, imported by the justfile (`import 'release.just'`).
#
# This file is identical in every project: per-project settings are the
# variables defined in the justfile (binary_name, binaries, release_targets…).
# Recipes needing cross tools enter the release shell (`nix develop .#release`)
# on their own, so they work from any shell.

# Prefix that runs a command inside the release devShell (cross targets, zig,
# cargo-deb, podman, gh), unless we are already in it.
release_shell := if env("IN_NIX_RELEASE_SHELL", "") == "1" { "" } else { "nix develop .#release --command" }

# `--bin a --bin b` for every shipped binary
bin_flags := prepend("--bin ", binaries)

# Tag HEAD and push the branch + tag to every release remote, without building.
# --atomic: the branch and the tag land together on each remote, so a tag never
# points at a commit the remote branch doesn't have.
# Usage: just tag v1.2.3
[doc("Tag HEAD and push branch + tag to every release remote (no build)")]
tag VERSION:
    git tag -a {{VERSION}} -m "Release {{VERSION}}"
    for remote in {{release_remotes}}; do git push --atomic "$remote" HEAD {{VERSION}}; done
    @echo "Pushed tag {{VERSION}} to: {{release_remotes}}"

# Build a release binary for the current platform
build-release:
    cargo build --release

# Usage: just build-release-cross aarch64-unknown-linux-musl
[doc("Build the release binaries for a cross-compilation target (cargo zigbuild)")]
build-release-cross TARGET:
    {{release_shell}} cargo zigbuild --release --workspace {{bin_flags}} --target {{TARGET}}

# Usage: just package v1.2.3 x86_64-unknown-linux-musl
[doc("Build and package one release target into dist/ (.tar.gz, .zip for Windows)")]
package VERSION TARGET:
    {{release_shell}} just _package {{VERSION}} {{TARGET}}

# Usage: just deb [TARGET]
[doc("Build static MUSL binaries and package `deb_packages` as .deb in dist/")]
deb TARGET="x86_64-unknown-linux-musl":
    {{release_shell}} just _deb {{TARGET}}

# Usage: just package-all v1.2.3
[doc("Build every release target + .debs into dist/ and write SHA256SUMS")]
package-all VERSION:
    {{release_shell}} just _package-all {{VERSION}}

# Full release: validate, build all targets, smoke-test the image, tag + push to
# every remote, then create the Codeberg and GitHub releases with the same
# assets and push the multi-arch image to Docker Hub (if `docker_image` is set).
# Requires CODEBERG_TOKEN env var with write:repository scope
#   (Codeberg → Settings → Applications → Generate New Token),
# an authenticated GitHub CLI (`gh auth login`), every remote in
# `release_remotes`, and podman logged in to Docker Hub (`podman login docker.io`).
# macOS binaries are not built locally: afterwards, run the GitHub release
# workflow by hand to add them to the GitHub release.
# Usage: just release v1.2.3
[doc("Build, tag and publish a release (Codeberg, GitHub, Docker Hub)")]
release VERSION:
    {{release_shell}} just _release {{VERSION}}

# Pulls from local dist/ if `just package-all VERSION` has been run; otherwise
# fetches the tarballs from the GitHub release.
# Usage: just docker-context v1.2.3
[doc("Stage the Linux release binaries into dist/docker/ (image build context)")]
docker-context VERSION:
    {{release_shell}} just _docker-context {{VERSION}}

# Usage: just docker-smoke v1.2.3
[doc("Build the distroless image for the host platform and smoke-test it")]
docker-smoke VERSION:
    {{release_shell}} just _docker-smoke {{VERSION}}

# Usage: just docker-publish v1.2.3
[doc("Build the multi-arch image and push it to Docker Hub")]
docker-publish VERSION:
    {{release_shell}} just _docker-publish {{VERSION}}

# --- Internal release helpers (prefixed _ to keep `just --list` clean) ---
# They expect to run inside the release shell.

_release VERSION:
    just _release-preflight {{VERSION}}
    just _package-all {{VERSION}}
    just _docker-smoke {{VERSION}}
    just tag {{VERSION}}
    just _release-codeberg {{VERSION}}
    just _release-github {{VERSION}}
    just _docker-publish {{VERSION}}
    @echo "✓ Release {{VERSION}} published:"
    @echo "  https://codeberg.org/{{codeberg_repo}}/releases/tag/{{VERSION}}"
    @echo "  https://github.com/{{github_repo}}/releases/tag/{{VERSION}}"
    @{{ if docker_image == "" { "true" } else { "echo '  https://hub.docker.com/r/" + replace(docker_image, "docker.io/", "") + "'" } }}

# Assert the musl release binaries are fully static (no ELF interpreter, no
# NEEDED libraries) and actually execute. Guards against accidentally
# reintroducing a runtime dependency (e.g. enabling zstd's pkg-config feature).
# If it's static it runs on any Linux. Each binary is run with `smoke_args`
# (empty = don't run), under a timeout so a daemon ignoring them can't hang.
_verify-static TARGET:
    #!/usr/bin/env bash
    set -euo pipefail
    # Only execute binaries the host CPU can run (x86_64 also runs i686).
    arch="$(echo {{TARGET}} | cut -d- -f1)"
    host="$(uname -m)"
    runnable=false
    if [[ "$arch" == "$host" || ( "$arch" == i686 && "$host" == x86_64 ) ]]; then runnable=true; fi
    for name in {{binaries}}; do
        bin="target/{{TARGET}}/release/$name"
        if readelf -l "$bin" | grep -q INTERP || readelf -d "$bin" 2>/dev/null | grep -q NEEDED; then
            echo "error: $bin is dynamically linked — expected a fully static musl build" >&2
            readelf -d "$bin" 2>/dev/null | grep NEEDED || true
            exit 1
        fi
        if [[ "$runnable" == true && -n "{{smoke_args}}" ]]; then
            timeout 10 "$bin" {{smoke_args}} >/dev/null
            echo "  ✓ {{TARGET}} $name is fully static and runs"
        else
            echo "  ✓ {{TARGET}} $name is fully static"
        fi
    done

_package VERSION TARGET:
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    mkdir -p dist
    echo "Building {{binaries}} {{VERSION}} for {{TARGET}}..."
    cargo zigbuild --release --workspace {{bin_flags}} --target {{TARGET}}
    if [[ "{{TARGET}}" == *-linux-musl* ]]; then
        just _verify-static {{TARGET}}
    fi
    name="{{release_name}}-{{VERSION}}-{{TARGET}}"
    stage="dist/$name"
    rm -rf "$stage"; mkdir -p "$stage"
    for doc in README* LICEN[CS]E* COPYING* CHANGELOG*; do
        if [[ -f "$doc" ]]; then cp "$doc" "$stage/"; fi
    done
    ext=""
    if [[ "{{TARGET}}" == *-windows-* ]]; then ext=".exe"; fi
    for bin in {{binaries}}; do
        cp "target/{{TARGET}}/release/$bin$ext" "$stage/"
    done
    if [[ "{{TARGET}}" == *-windows-* ]]; then
        rm -f "dist/$name.zip"
        (cd dist && zip -qr "$name.zip" "$name")
    else
        tar -C dist -czf "dist/$name.tar.gz" "$name"
    fi
    rm -rf "$stage"
    echo "  packaged $(ls "dist/$name".*)"

# cargo-deb reads package metadata from each package's Cargo.toml (add
# [package.metadata.deb] to customise) and maps the Rust target to the Debian arch.
_deb TARGET:
    #!/usr/bin/env bash
    set -euo pipefail
    target="{{TARGET}}"
    mkdir -p dist
    cargo zigbuild --release --workspace {{bin_flags}} --target "$target"
    just _verify-static "$target"
    for pkg in {{deb_packages}}; do
        # --no-build: package the binaries we just built (avoid a redundant rebuild).
        # --no-strip: the release profile already strips (strip = true), and
        # cargo-deb would otherwise look for a target-specific `strip`.
        # cargo-deb prints the path of the generated package on stdout.
        deb="$(cargo deb -p "$pkg" --no-build --no-strip --target "$target" --output dist/)"
        echo "  packaged $deb"
    done

_package-all VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    # dist/*.deb is cleared so that, afterwards, every .deb in dist/ belongs to
    # this release (workspace packages may carry different versions).
    rm -f dist/{{release_name}}-{{VERSION}}-* dist/*.deb
    for target in {{release_targets}}; do
        just _package {{VERSION}} "$target"
    done
    if [[ -n "{{deb_packages}}" ]]; then
        for target in {{deb_targets}}; do
            just _deb "$target"
        done
    fi
    mapfile -t assets < <(just _assets {{VERSION}})
    (cd dist && sha256sum "${assets[@]#dist/}" > {{release_name}}-{{VERSION}}-SHA256SUMS)
    echo "Artifacts:"
    just _assets {{VERSION}}

# List the release assets for VERSION in dist/ (archives, .debs, SHA256SUMS)
_assets VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    printf '%s\n' dist/{{release_name}}-{{VERSION}}-* dist/*.deb

_release-preflight VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    tools=(cargo-zigbuild zig cargo-deb gh jq xh zip git-cliff readelf)
    if [[ -n "{{docker_image}}" ]]; then tools+=(podman); fi
    for tool in "${tools[@]}"; do
        if ! command -v "$tool" >/dev/null; then
            echo "error: $tool not found — run inside \`nix develop .#release\`" >&2
            exit 1
        fi
    done
    for remote in {{release_remotes}}; do
        if ! git remote get-url "$remote" >/dev/null 2>&1; then
            echo "error: git remote '$remote' is missing" >&2
            echo "  e.g. git remote add $remote git@github.com:{{github_repo}}.git" >&2
            exit 1
        fi
    done
    if [[ -n "{{docker_image}}" ]] && ! podman login --get-login docker.io >/dev/null 2>&1; then
        echo "error: podman is not logged in to Docker Hub — run \`podman login docker.io\`" >&2
        exit 1
    fi
    if [[ -z "${CODEBERG_TOKEN:-}" ]]; then
        echo "error: CODEBERG_TOKEN not set" >&2
        echo "  Create one at https://codeberg.org/user/settings/applications (scope: write:repository)" >&2
        exit 1
    fi
    if ! gh auth status --hostname github.com >/dev/null 2>&1; then
        echo "error: GitHub CLI is not authenticated — run \`gh auth login\`" >&2
        exit 1
    fi
    if git rev-parse -q --verify "refs/tags/{{VERSION}}" >/dev/null; then
        echo "error: tag {{VERSION}} already exists" >&2
        exit 1
    fi
    # The tag points at HEAD, so the assets must be built from exactly HEAD.
    if [[ -n "$(git status --porcelain)" ]]; then
        echo "error: working tree has uncommitted changes" >&2
        exit 1
    fi
    expected="$(echo {{VERSION}} | sed 's/^v//')"
    actual="$(cargo metadata --no-deps --format-version 1 | jq -r '[.packages[] | select(.targets[] | .kind[0] == "bin" and .name == "{{binary_name}}") | .version][0]')"
    if [[ "$expected" != "$actual" ]]; then
        echo "error: VERSION ($expected) does not match the {{binary_name}} package version ($actual)" >&2
        echo "  Update Cargo.toml + Cargo.lock, commit, then retry." >&2
        exit 1
    fi

_release-codeberg VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    api="{{codeberg_api}}/repos/{{codeberg_repo}}"
    auth="Authorization:token ${CODEBERG_TOKEN}"
    notes="$(git cliff --latest --strip header 2>/dev/null || echo 'See CHANGELOG.md for details.')"
    prerelease=false
    if [[ "{{VERSION}}" == *-* ]]; then prerelease=true; fi
    echo "Creating Codeberg release..."
    response="$(xh --check-status --ignore-stdin POST "$api/releases" "$auth" \
        tag_name={{VERSION}} name={{VERSION}} body="$notes" \
        draft:=false prerelease:="$prerelease")"
    release_id="$(jq -r '.id' <<<"$response")"
    echo "  release id: $release_id"
    mapfile -t assets < <(just _assets {{VERSION}})
    for f in "${assets[@]}"; do
        name="$(basename "$f")"
        echo "  uploading $name"
        xh --check-status --ignore-stdin --form POST "$api/releases/$release_id/assets" "$auth" \
            name=="$name" attachment@"$f" > /dev/null
    done

# --verify-tag: fail instead of letting gh create the tag on GitHub.
_release-github VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    mapfile -t assets < <(just _assets {{VERSION}})
    notes="$(mktemp)"
    trap 'rm -f "$notes"' EXIT
    git cliff --latest --strip header > "$notes" 2>/dev/null || echo 'See CHANGELOG.md for details.' > "$notes"
    prerelease=()
    if [[ "{{VERSION}}" == *-* ]]; then prerelease=(--prerelease); fi
    echo "Creating GitHub release..."
    gh release create {{VERSION}} "${assets[@]}" --repo {{github_repo}} --title {{VERSION}} \
        --notes-file "$notes" --verify-tag "${prerelease[@]}"

# Each binary lands as dist/docker/<binary_name>-linux-$TARGETARCH (amd64,
# arm64, arm), the name the Dockerfile copies.
_docker-context VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    rm -rf dist/docker; mkdir -p dist/docker
    for pair in {{docker_platforms}}; do
        platform="${pair%%=*}"
        rust_target="${pair##*=}"
        # linux/arm/v7 -> arm, matching buildah's TARGETARCH
        docker_arch="${platform#linux/}"; docker_arch="${docker_arch%%/*}"
        name="{{release_name}}-{{VERSION}}-${rust_target}"
        archive="dist/$name.tar.gz"
        if [[ ! -f "$archive" ]]; then
            echo "fetching $archive from GitHub..."
            xh --check-status --ignore-stdin --follow --download --output "$archive" \
                "https://github.com/{{github_repo}}/releases/download/{{VERSION}}/$name.tar.gz"
        fi
        tar -xzf "$archive" -C dist/docker --strip-components=1 "$name/{{binary_name}}"
        mv "dist/docker/{{binary_name}}" "dist/docker/{{binary_name}}-linux-${docker_arch}"
    done
    echo "image build context ready:"
    ls -la dist/docker

# The base is essentially scratch (distroless/static), so a passing smoke run
# proves the binary runs on the most minimal Linux there is.
_docker-smoke VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -z "{{docker_image}}" ]]; then echo "docker_image is empty: no image to smoke-test"; exit 0; fi
    just _docker-context {{VERSION}}
    image="{{lowercase(binary_name)}}:smoke"
    podman build -t "$image" -f Dockerfile dist/docker
    out="$(podman run --rm "$image" {{smoke_args}})"
    echo "  ✓ distroless image runs: $out"

# Pushes :X.Y.Z and :latest (prereleases only get :X.Y.Z). The Dockerfile only
# COPYs a prebuilt static binary (no RUN), so foreign platforms need no
# QEMU/binfmt emulation.
_docker-publish VERSION:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -z "{{docker_image}}" ]]; then echo "docker_image is empty: no image to publish"; exit 0; fi
    just _docker-context {{VERSION}}
    ver="{{VERSION}}"; ver="${ver#v}"
    platforms=""
    for pair in {{docker_platforms}}; do platforms+="${platforms:+,}${pair%%=*}"; done
    manifest="{{lowercase(binary_name)}}:${ver}"
    podman manifest rm "$manifest" >/dev/null 2>&1 || true
    podman build --platform "$platforms" --manifest "$manifest" -f Dockerfile dist/docker
    tags=("$ver")
    if [[ "$ver" != *-* ]]; then tags+=(latest); fi
    for tag in "${tags[@]}"; do
        echo "pushing {{docker_image}}:$tag ($platforms)"
        podman manifest push --all "$manifest" "docker://{{docker_image}}:$tag"
    done
