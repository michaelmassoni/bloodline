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
          pname = "bloodline";
          version = (pkgs.lib.importTOML ./Cargo.toml).workspace.package.version;
          src = pkgs.lib.cleanSource ./.;
          cargoLock.lockFile = ./Cargo.lock;
          # The desktop app and the `bloodline` command-line tool.
          cargoBuildFlags = [ "-p" "bloodline-desktop" "-p" "bloodline-cli" ];
          doCheck = false; # tests run in CI through the dev shell
          nativeBuildInputs = with pkgs; [ pkg-config wrapGAppsHook4 ];
          buildInputs = with pkgs; [ gtk4 libadwaita ];
          postInstall = ''
            id=io.github.michaelmassoni.Bloodline
            install -Dm644 desktop/data/$id.desktop $out/share/applications/$id.desktop
            install -Dm644 desktop/data/$id.metainfo.xml $out/share/metainfo/$id.metainfo.xml
            install -Dm644 desktop/data/$id.mime.xml $out/share/mime/packages/$id.xml
            cp -r desktop/data/icons $out/share/icons
          '';
          meta = {
            description = "A family tree kept in a file you own";
            homepage = "https://github.com/michaelmassoni/bloodline";
            license = pkgs.lib.licenses.gpl3Plus;
            platforms = pkgs.lib.platforms.linux;
            mainProgram = "bloodline-desktop";
          };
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
