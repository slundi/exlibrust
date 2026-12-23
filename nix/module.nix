# NixOS module: installs exlibrust with a system-wide configuration.
#
# `programs.exlibrust.settings` is written to /etc/exlibrust/config.toml (see
# the commented template the program writes to ~/.config/exlibrust/config.toml,
# or `TEMPLATE` in crates/core/src/config/mod.rs, for every key). The
# installed `exlibrust` passes `--config /etc/exlibrust/config.toml` unless
# the command line already names a configuration file (`-c` / `--config`).
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.exlibrust;
  tomlFormat = pkgs.formats.toml { };
  configPath = "/etc/exlibrust/config.toml";

  # A section of the file: any TOML key, plus the typed options given.
  section =
    description: options:
    lib.mkOption {
      inherit description;
      default = { };
      type = lib.types.submodule {
        freeformType = tomlFormat.type;
        inherit options;
      };
    };

  optional =
    type: description: example:
    lib.mkOption {
      type = lib.types.nullOr type;
      default = null;
      inherit description example;
    };

  # Unset typed options (null) and empty sections are left out of the file:
  # exlibrust applies its own defaults to every missing key.
  removeNulls = lib.filterAttrsRecursive (_: value: value != null);
  settingsFile = lib.filterAttrs (_: value: value != { }) (removeNulls cfg.settings);

  apiKeys = lib.filter (key: cfg.settings.online ? ${key}) [
    "google_books_key"
    "comic_vine_key"
  ];

  exlibrust = lib.getExe' cfg.package "exlibrust";
  launcher = pkgs.writeShellScript "exlibrust" ''
    for argument in "$@"; do
      case "$argument" in
        --) break ;;
        -c | -c?* | --config | --config=* | --bpaf-complete*) exec ${exlibrust} "$@" ;;
      esac
    done
    exec ${exlibrust} --config ${configPath} "$@"
  '';
  wrapped = pkgs.symlinkJoin {
    name = "exlibrust-system-config";
    paths = [ cfg.package ];
    postBuild = ''
      rm "$out/bin/exlibrust"
      cp ${launcher} "$out/bin/exlibrust"
    '';
    meta = (cfg.package.meta or { }) // {
      mainProgram = "exlibrust";
    };
  };
in
{
  options.programs.exlibrust = {
    enable = lib.mkEnableOption "exlibrust, the e-book and manga library manager";

    package = lib.mkPackageOption pkgs "exlibrust" { };

    settings = lib.mkOption {
      default = { };
      description = ''
        Content of /etc/exlibrust/config.toml. Every key is optional; unset
        keys keep exlibrust's defaults. Unknown sections are rejected here,
        unknown keys by exlibrust when it starts. `~` in paths is expanded to
        the home folder of the user running exlibrust.

        The file is world-readable in the Nix store: do not put API keys
        here on a shared machine.
      '';
      example = lib.literalExpression ''
        {
          library = { path = "~/Books"; mode = "referenced"; };
          online.offline = true;
          devices.kobo = { width = 1264; height = 1680; };
          keys.library.down = [ "j" "Down" ];
        }
      '';
      type = lib.types.submodule {
        options = {
          library = section "`[library]`: folder, mode, file name pattern, mouse." {
            path = optional lib.types.str "Library folder (`~` is the user's home)." "~/Books";
            mode = optional (lib.types.enum [
              "managed"
              "referenced"
            ]) "Mode used when the library is created." "referenced";
            pattern =
              optional lib.types.str "How book files are named, relative to the library folder."
                "<author>/[<saga>/][<number> - ]<title>";
          };
          import = section "`[import]`: duplicate skipping, thumbnail height." { };
          limits = section "`[limits]`: archive entry count and size caps." { };
          reader = section "`[reader]`: EPUB column width, margins, mouse." {
            max_width =
              optional (lib.types.ints.between 20 65535) "Maximum width of the EPUB text column, in cells."
                100;
          };
          online = section "`[online]`: timeout, retries, cache, offline mode, API keys." {
            offline = optional lib.types.bool "Never go online: answers come from the cache only." true;
          };
          devices = section "`[devices.<name>]`: e-reader profiles." { };
          colours = section "`[colours]`: interface colours." { };
          keys = section "`[keys.<screen>]`: key bindings." { };
        };
      };
    };

    configFile = lib.mkOption {
      type = lib.types.path;
      readOnly = true;
      default = tomlFormat.generate "exlibrust-config.toml" settingsFile;
      defaultText = lib.literalMD "generated from `settings`";
      description = "The generated configuration file, linked to /etc/exlibrust/config.toml.";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ wrapped ];
    environment.etc."exlibrust/config.toml".source = cfg.configFile;
    warnings = lib.optional (apiKeys != [ ]) ''
      programs.exlibrust.settings.online: ${lib.concatStringsSep ", " apiKeys} will be
      world-readable in the Nix store. Prefer a per-user configuration
      (exlibrust --config ~/.config/exlibrust/config.toml).
    '';
  };
}
