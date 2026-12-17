self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.jellybean;
in
{
  options.programs.jellybean = {
    enable = lib.mkEnableOption "Jellybean";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "jellybean.packages.\${system}.default";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];
  };
}
