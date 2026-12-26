# Development shell and Linux compositor package for Sugarplum.
#
# On macOS the shell deliberately avoids Nix's compiler wrapper and SDK so that
# `just check` and `just build-overlays` use Apple's Command Line
# Tools (clang, ar, otool, MacOSX.sdk) as they hard-code.
{
  description = "Sugarplum: Apple macOS Big Sur apps on Darling with a native Wayland compositor";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            }
          )
        );
    in
    {
      devShells = forAllSystems (
        pkgs:
        let
          inherit (pkgs) lib stdenv;

          rustToolchain = pkgs.rust-bin.stable.latest.default.override {
            extensions = [
              "rust-src"
              "rust-analyzer"
              "clippy"
              "rustfmt"
            ];
            targets = [
              "x86_64-apple-darwin"
              "x86_64-unknown-linux-gnu"
            ]
            ++ lib.optional stdenv.hostPlatform.isDarwin "aarch64-apple-darwin";
          };

          # rust-overlay propagates Nix's clang wrapper; relinking only bin/ and
          # lib/ drops it so the Darwin shell keeps using Apple's toolchain.
          toolchain = pkgs.buildEnv {
            name = "sugarplum-rust-toolchain";
            paths = [ rustToolchain ];
            pathsToLink = [
              "/bin"
              "/lib"
            ];
          };

          # Expose only objdump: GNU binutils must not shadow Apple's ar/nm/otool.
          gnuObjdump = pkgs.writeShellScriptBin "gnu-objdump" ''
            exec ${pkgs.binutils-unwrapped}/bin/objdump "$@"
          '';

          tools =
            with pkgs;
            [
              toolchain
              just
              lychee
              python3
              shellcheck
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

          # Libraries that winit/smithay load at runtime.
          runtimeLibs = with pkgs; [
            wayland
            libxkbcommon
            libGL
            libgbm
            libinput
            seatd
            systemdLibs
          ];
        in
        {
          default =
            if stdenv.hostPlatform.isDarwin then
              pkgs.mkShellNoCC { packages = tools; }
            else
              pkgs.mkShell {
                packages = tools ++ [ pkgs.pkg-config ];
                buildInputs = runtimeLibs ++ [ pkgs.libdrm ];
                LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
              };
        }
      );

      packages = forAllSystems (
        pkgs:
        nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux (
          let
            sugarplum-windowserver = pkgs.rustPlatform.buildRustPackage {
              pname = "sugarplum-windowserver";
              version = "0.1.0";

              src = pkgs.lib.fileset.toSource {
                root = ./.;
                fileset = pkgs.lib.fileset.unions [
                  ./Cargo.toml
                  ./Cargo.lock
                  ./crates
                ];
              };

              # Builtin git fetching covers the pinned smithay rev.
              cargoLock = {
                lockFile = ./Cargo.lock;
                allowBuiltinFetchGit = true;
              };

              cargoBuildFlags = [
                "-p"
                "sugarplum-windowserver"
              ];
              doCheck = false;

              nativeBuildInputs = with pkgs; [
                pkg-config
                makeWrapper
              ];
              buildInputs = with pkgs; [
                seatd
                libinput
                libgbm
                libdrm
                libGL
                libxkbcommon
                wayland
                systemdLibs
              ];

              # winit dlopens these at runtime.
              postFixup = ''
                wrapProgram $out/bin/sugarplum-windowserver \
                  --prefix LD_LIBRARY_PATH : ${
                    pkgs.lib.makeLibraryPath (
                      with pkgs;
                      [
                        wayland
                        libxkbcommon
                        libGL
                        libgbm
                        libinput
                        seatd
                      ]
                    )
                  }
              '';

              meta.mainProgram = "sugarplum-windowserver";
            };
          in
          {
            inherit sugarplum-windowserver;
            default = sugarplum-windowserver;
          }
        )
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
