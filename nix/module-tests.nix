# Evaluation tests of the NixOS module (nix/module.nix), run with
#   nix eval .#checks.x86_64-linux.nixos-module.summary
# (`failures` lists the failed tests). The generated TOML and the launcher are
# read back through import-from-derivation; a stub stands in for the binary,
# so nothing is compiled.
{
  nixpkgs,
  module,
  system,
}:
let
  inherit (nixpkgs) lib;
  pkgs = nixpkgs.legacyPackages.${system};

  # Prints the arguments it receives, one per line.
  stub = pkgs.writeShellScriptBin "exlibrust" ''printf '%s\n' "$@"'';

  evaluate =
    settings:
    (lib.nixosSystem {
      modules = [
        module
        {
          nixpkgs.hostPlatform = system;
          system.stateVersion = "25.11";
          programs.exlibrust = settings;
        }
      ];
    }).config;
  enabled = extra: evaluate ({ package = lib.mkForce stub; } // extra // { enable = true; });

  generated =
    config: builtins.fromTOML (builtins.readFile config.environment.etc."exlibrust/config.toml".source);
  rejected =
    settings:
    !(builtins.tryEval (
      builtins.deepSeq (enabled { inherit settings; }).programs.exlibrust.settings true
    )).success;
  installed =
    config:
    lib.filter (package: package.name == "exlibrust-system-config") config.environment.systemPackages;

  # Arguments the installed launcher gives the binary, for each command line.
  launches =
    commands:
    let
      launcher = "${lib.head (installed (enabled { }))}/bin/exlibrust";
      output = pkgs.runCommand "exlibrust-launcher-test" { } (
        lib.concatMapStrings (command: ''
          ${launcher} ${command} | paste -sd ' ' >> $out
        '') commands
      );
    in
    lib.splitString "\n" (lib.removeSuffix "\n" (builtins.readFile output));

  failures = lib.runTests {
    test_disabled_installs_nothing = {
      expr =
        let
          config = evaluate { };
        in
        [
          (config.environment.etc ? "exlibrust/config.toml")
          (installed config)
        ];
      expected = [
        false
        [ ]
      ];
    };

    test_flake_module_defaults_to_the_flake_package = {
      expr = (evaluate { }).programs.exlibrust.package.pname;
      expected = "exlibrust";
    };

    test_enabled_installs_the_launcher_and_an_empty_file = {
      expr = [
        (lib.length (installed (enabled { })))
        (generated (enabled { }))
      ];
      expected = [
        1
        { }
      ];
    };

    test_settings_are_written_without_unset_options = {
      expr = generated (enabled {
        settings = {
          library = {
            path = "~/Books";
            mode = "referenced";
            sync_on_start = false;
          };
          reader.max_width = 100;
          online.offline = true;
          limits.max_entries = 5000;
          devices.kobo = {
            width = 1264;
            formats = [
              "epub"
              "cbz"
            ];
          };
          colours.accent = "#ff8800";
          keys.library.down = [
            "j"
            "Down"
          ];
        };
      });
      expected = {
        library = {
          path = "~/Books";
          mode = "referenced";
          sync_on_start = false;
        };
        reader.max_width = 100;
        online.offline = true;
        limits.max_entries = 5000;
        devices.kobo = {
          width = 1264;
          formats = [
            "epub"
            "cbz"
          ];
        };
        colours.accent = "#ff8800";
        keys.library.down = [
          "j"
          "Down"
        ];
      };
    };

    test_invalid_values_are_rejected = {
      expr = map rejected [
        { library.mode = "copied"; }
        { reader.max_width = 10; }
        { online.offline = "yes"; }
        { libary.path = "~/Books"; }
      ];
      expected = [
        true
        true
        true
        true
      ];
    };

    test_valid_values_are_accepted = {
      expr = rejected { library.mode = "managed"; };
      expected = false;
    };

    test_api_keys_raise_a_warning = {
      expr = map (settings: lib.length (enabled { inherit settings; }).warnings) [
        { online.offline = true; }
        { online.comic_vine_key = "secret"; }
      ];
      expected = [
        0
        1
      ];
    };

    test_launcher_adds_the_system_file_unless_one_is_given = {
      expr = launches [
        "list"
        "-c my.toml list"
        "--config=my.toml list"
        "-l /books info 3"
      ];
      expected = [
        "--config /etc/exlibrust/config.toml list"
        "-c my.toml list"
        "--config=my.toml list"
        "--config /etc/exlibrust/config.toml -l /books info 3"
      ];
    };
  };
in
pkgs.runCommand "nixos-module-tests"
  {
    passthru = {
      inherit failures;
      summary =
        if failures == [ ] then
          "all NixOS module tests passed"
        else
          throw "NixOS module tests failed: ${builtins.toJSON failures}";
    };
  }
  ''
    # ${builtins.toJSON failures}
    ${if failures == [ ] then "touch $out" else "exit 1"}
  ''
