{
  description = "Bloodline: dev shell (Rust toolchain + GTK4/libadwaita). The Android shell arrives with the Android app.";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
    in {
      packages.${system} = rec {
        desktop = pkgs.rustPlatform.buildRustPackage {
          pname = "bloodline-desktop";
          version = "0.0.0";
          src = pkgs.lib.cleanSource ./.;
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = [ "-p" "bloodline-desktop" ];
          doCheck = false; # tests run in CI through the dev shell
          nativeBuildInputs = with pkgs; [ pkg-config wrapGAppsHook4 ];
          buildInputs = with pkgs; [ gtk4 libadwaita ];
          meta.mainProgram = "bloodline-desktop";
        };
        default = desktop;
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [
          cargo rustc clippy rustfmt rust-analyzer
          # Desktop app (milestone 4): gtk4-rs + libadwaita
          pkg-config gtk4 libadwaita
        ];
        RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        # GSettings schemas for GTK (file dialogs, settings) when running from the dev shell.
        shellHook = ''
          export XDG_DATA_DIRS="${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk4}/share/gsettings-schemas/${pkgs.gtk4.name}:''${XDG_DATA_DIRS:-/run/current-system/sw/share}"
        '';
      };
    };
}
