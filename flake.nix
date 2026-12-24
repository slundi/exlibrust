# When adding new tools to this template, always check the official registry to
# find the correct attribute name:
# * Search Tool: NixOS Package Search
# * Usage: If you find ripgrep, simply add pkgs.ripgrep to the buildInputs in your flake.nix.
{
  description = "exlibrust — e-book and manga library manager, reader and e-reader sync";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay.url = "github:oxalica/rust-overlay";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      rust-overlay,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs { inherit system overlays; };
        extensions = with pkgs.vscode-extensions; [
          rust-lang.rust-analyzer
          tamasfe.even-better-toml
          jnoortheen.nix-ide
          vadimcn.vscode-lldb
          redhat.vscode-yaml
        ];

        # Define the rust toolchain from your toml (host target only)
        rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;

        # Release toolchain: same version and components, plus the std of every
        # target `just package-all` cross-builds (keep in sync with
        # `release_targets` in the justfile). Only the release shell uses it,
        # so day-to-day development and CI don't download them.
        releaseToolchain = rustToolchain.override {
          targets = [
            "x86_64-unknown-linux-musl"
            "aarch64-unknown-linux-musl"
            "i686-unknown-linux-musl"
            "armv7-unknown-linux-musleabihf"
            "arm-unknown-linux-musleabihf"
            # No Windows: built natively by the manual GitHub release workflow
            # (unrar_sys cannot be cross-compiled to Windows).
          ];
        };

        # cargo-zigbuild writes glibc's arm-features.h into zig's lib dir before
        # any arm build (ziglang/zig#3287), which fails on the read-only Nix
        # store. Point zig (ZIG_LIB_DIR) at a symlinked lib dir that has it.
        zigLibDir = pkgs.runCommand "zig-lib-arm-features" { } ''
          cp -rs ${pkgs.zig}/lib/zig $out
          chmod -R u+w $out
          install -m644 ${pkgs.cargo-zigbuild.src}/src/linux/arm-features.h \
            $out/libc/glibc/sysdeps/arm/arm-features.h
        '';

        # Read workspace metadata from Cargo.toml for reuse below
        cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      in
      {
        # `nix build` and `nix run` — builds the release binary
        packages.default = pkgs.rustPlatform.buildRustPackage {
          pname = "exlibrust";
          version = cargoToml.workspace.package.version;
          src = ./.;
          # Cargo.lock must be committed (true for executables — see .gitignore)
          cargoLock.lockFile = ./Cargo.lock;
          # The HTTP client (reqwest + rustls) loads the system CA certificates
          # when it is built, even for the tests against a local server; the
          # build sandbox has none. cacert's hook sets SSL_CERT_FILE.
          nativeCheckInputs = [ pkgs.cacert ];
        };

        # `nix build .#gui` / `nix run .#gui` — the Tauri GUI. cargo-tauri's
        # hook runs `cargo tauri build` (front-end built by tauri.conf.json's
        # beforeBuildCommand, offline from the npm cache below) and installs
        # the bundle's /usr tree: binary, desktop entry with the file
        # associations, icons. wrapGAppsHook3 points the binary at GTK's
        # schemas and modules (file dialogs, TLS through glib-networking).
        packages.gui = pkgs.rustPlatform.buildRustPackage {
          pname = "exlibrust-gui";
          version = cargoToml.workspace.package.version;
          # Without a local front-end build (node_modules, dist): the build
          # installs its own from the npm cache.
          src = pkgs.lib.cleanSourceWith {
            src = ./.;
            filter =
              path: type:
              !(builtins.elem (baseNameOf path) [
                "node_modules"
                "dist"
                "target"
              ]);
          };
          cargoLock.lockFile = ./Cargo.lock;
          buildAndTestSubdir = "crates/gui";
          # Front-end dependencies, fetched once by hash: update the hash with
          # `prefetch-npm-deps crates/gui/ui/package-lock.json` after changing
          # the lockfile.
          npmDeps = pkgs.fetchNpmDeps {
            name = "exlibrust-gui-npm-deps";
            src = ./crates/gui/ui;
            hash = "sha256-/8AqOXzJo8pFrm2kmGwWRhSx8Y2gDI7lDraScl53pNY=";
          };
          npmRoot = "crates/gui/ui";
          nativeBuildInputs =
            with pkgs;
            [
              cargo-tauri.hook
              nodejs
              npmHooks.npmConfigHook
              pkg-config
            ]
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.wrapGAppsHook3 ];
          buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (
            with pkgs;
            [
              webkitgtk_4_1
              gtk3
              libsoup_3
              glib
              glib-networking
              librsvg
              xdotool
              gsettings-desktop-schemas
            ]
          );
          nativeCheckInputs = [ pkgs.cacert ];
          meta.mainProgram = "exlibrust-gui";
        };

        devShells.default = pkgs.mkShell {
          # Faster linker for native glibc builds. Set here rather than in
          # .cargo/config.toml so environments without mold (CI) still link.
          CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-C link-arg=-fuse-ld=mold";

          buildInputs = with pkgs; [
            rustToolchain
            cargo-dist
            cargo-nextest
            cargo-machete
            cargo-audit
            cargo-deny
            cargo-outdated # Reports dependencies with newer releases available
            cargo-llvm-cov # Coverage instrumentation via LLVM
            prek # pre-commit
            gitleaks # The compiled secret scanner or trufflehog or ripgrep
            just # Command runner
            bacon # Background checker (cargo check/clippy/test on save)
            git-cliff # Changelog generator from conventional commits
            mold # Fast linker (enabled via CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS)
            dprint # Formatter for JSON, TOML, Markdown
            nixfmt # Nix formatter (RFC 166)
            yamlfmt # YAML formatter
            nil # Nix language server (referenced in .vscode/settings.json)
          ];

          # This runs when the shell starts
          shellHook = ''
            echo "Rust Dev Shell Loaded"

            # Enrich the system-installed VSCodium with our extensions,
            # only adding those not already present in the user's profile.
            if command -v codium >/dev/null 2>&1; then
              ext_dir="$HOME/.vscode-oss/extensions"
              mkdir -p "$ext_dir"
              installed=$(codium --list-extensions 2>/dev/null | tr '[:upper:]' '[:lower:]')
              added=0
              for ext_pkg in ${pkgs.lib.concatMapStringsSep " " (e: "${e}") extensions}; do
                for src in "$ext_pkg"/share/vscode/extensions/*/; do
                  [ -d "$src" ] || continue
                  name=$(basename "$src")
                  lower=$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]')
                  if ! printf '%s\n' "$installed" | grep -qxF "$lower"; then
                    cp -rL --no-preserve=mode,ownership "$src" "$ext_dir/$name"
                    echo "  + added VSCodium extension: $name"
                    added=$((added + 1))
                  fi
                done
              done
              if [ "$added" -eq 0 ]; then
                echo "Tip: Run 'codium .' — all flake-provided extensions already installed."
              else
                echo "Tip: Restart VSCodium to pick up $added new extension(s)."
              fi
            else
              echo "Note: 'codium' not found on PATH — skipping extension seeding."
            fi

            # Automatically install hooks if .git exists
            if [ -d .git ] && command -v prek >/dev/null; then
              prek install
            fi
          '';
        };

        # Release shell (`nix develop .#release`): the default shell with the
        # cross targets added to the toolchain, plus the release tools. The
        # release recipes (release.just) enter it on their own.
        devShells.release = self.devShells.${system}.default.overrideAttrs (old: {
          buildInputs = [
            releaseToolchain
          ]
          ++ builtins.filter (input: input != rustToolchain) old.buildInputs
          ++ (with pkgs; [
            cargo-zigbuild # Cross-compiling: zig is the C compiler + linker for every target
            zig
            cargo-deb # .deb packages
            zip # Windows archives
            xh # Codeberg API + fetching release assets
            jq # Parses API responses
            github-cli # GitHub releases
            # Daemonless image builds (`just docker-smoke`, `just docker-publish`).
            # Needs `virtualisation.containers.enable = true;` in the NixOS config
            # for /etc/containers (policy.json, registries.conf).
            podman
          ]);
          # Lets `cargo zigbuild` target arm/armv7 (see zigLibDir above).
          ZIG_LIB_DIR = "${zigLibDir}";
          # Tells release.just it is already inside this shell.
          IN_NIX_RELEASE_SHELL = "1";
          shellHook = ''
            echo "Rust Release Shell Loaded (cross targets, zig, cargo-deb, gh)"
          '';
        });

        # GUI shell (`nix develop .#gui`): the default shell plus what the
        # Tauri GUI (crates/gui) builds and runs with: WebKitGTK and its GTK
        # stack (Linux), node for the Svelte front-end, the Tauri CLI. Kept
        # apart so the default shell and the TUI CI jobs stay light; the
        # `just gui-*` recipes need it.
        devShells.gui = self.devShells.${system}.default.overrideAttrs (old: {
          nativeBuildInputs = (old.nativeBuildInputs or [ ]) ++ [ pkgs.pkg-config ];
          buildInputs =
            old.buildInputs
            ++ (with pkgs; [
              nodejs # Svelte + Vite front-end (npm)
              cargo-tauri # `cargo tauri dev` / `cargo tauri build`
            ])
            ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (
              with pkgs;
              [
                webkitgtk_4_1 # the webview (Tauri 2 needs the 4.1 API, libsoup 3)
                gtk3
                libsoup_3
                glib
                librsvg # SVG icons in GTK
                xdotool # libxdo: menu accelerators (muda)
                gsettings-desktop-schemas # file dialogs read GSettings schemas
                xvfb-run # `just gui-e2e`: the app under WebKitWebDriver on a virtual display
              ]
            );
          # Tells the `just gui-*` recipes they are already inside this shell.
          IN_NIX_GUI_SHELL = "1";
          shellHook = old.shellHook + ''
            ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              # GTK file dialogs abort without their GSettings schemas.
              export XDG_DATA_DIRS="${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
            ''}
            echo "GUI Shell Loaded (WebKitGTK, node, cargo-tauri)"
          '';
        });

        # App definition (allows 'nix run')
        apps.default = flake-utils.lib.mkApp {
          drv = self.packages.${system}.default;
        };
        apps.gui = flake-utils.lib.mkApp {
          drv = self.packages.${system}.gui;
        };

        # Evaluation tests of the NixOS module (NixOS evaluates on Linux only):
        # nix eval .#checks.x86_64-linux.nixos-module.summary
        checks = nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
          nixos-module = import ./nix/module-tests.nix {
            inherit nixpkgs system;
            module = self.nixosModules.default;
          };
        };
      }
    )
    // {
      # NixOS module: `programs.exlibrust` (package + /etc/exlibrust/config.toml)
      nixosModules.default =
        { lib, pkgs, ... }:
        {
          imports = [ ./nix/module.nix ];
          programs.exlibrust.package = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };
    };
}
