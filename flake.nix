# Development shell for the metarepo: the harness, the VMs and Apple's media.
#
# rust/ and compat/ have flakes of their own, and the recipes run their parts in those shells
# (scripts/in-submodule.sh). On macOS there is no Nix compiler here, so that `just build-overlays`
# uses Apple's Command Line Tools (clang, otool, MacOSX.sdk) as its scripts hard-code.
{
  description = "Sugarplum: Apple macOS Big Sur apps on Darling with a native Wayland compositor";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = forAllSystems (
        pkgs:
        let
          inherit (pkgs) lib stdenv;

          # Expose only objdump: GNU binutils must not shadow Apple's ar/nm/otool.
          gnuObjdump = pkgs.writeShellScriptBin "gnu-objdump" ''
            exec ${pkgs.binutils-unwrapped}/bin/objdump "$@"
          '';
        in
        {
          default = pkgs.mkShellNoCC {
            packages =
              with pkgs;
              [
                just
                lychee
                python3
                shellcheck
                gawk
                zstd
                xar
                ipsw
                git
                gh
                expect
                openssh
                gnuObjdump
              ]
              ++ lib.optional stdenv.hostPlatform.isDarwin _7zz
              ++ lib.optional stdenv.hostPlatform.isLinux p7zip;
          };
        }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
