self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.jellybean;
  ini = pkgs.formats.ini { listToValue = lib.concatMapStringsSep ";" toString; };
in
{
  options.programs.jellybean = {
    enable = lib.mkEnableOption "Jellybean";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "jellybean.packages.\${system}.default";
    };
    settings = lib.mkOption {
      inherit (ini) type;
      default = { };
      example = {
        window.width = 1000;
        view.greeting = "Hi";
      };
      description = "Written to $XDG_CONFIG_HOME/jellybean/config.ini.";
    };
    keybindings = lib.mkOption {
      type = lib.types.attrsOf (lib.types.listOf lib.types.str);
      default = { };
      example = {
        quit = [
          "<Ctrl>q"
          "<Alt>F4"
        ];
        new-window = [ ];
      };
      description = "Binding name to keys, written to $XDG_CONFIG_HOME/jellybean/keybindings.ini. An empty list unbinds it; see jellybean(1) for the names.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
    xdg.configFile."jellybean/config.ini" = lib.mkIf (cfg.settings != { }) {
      source = ini.generate "jellybean-config.ini" cfg.settings;
    };
    xdg.configFile."jellybean/keybindings.ini" = lib.mkIf (cfg.keybindings != { }) {
      source = ini.generate "jellybean-keybindings.ini" { inherit (cfg) keybindings; };
    };
  };
}
