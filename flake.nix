{
  description = "Bloodline: dev shell (Rust toolchain + GTK4/libadwaita). The Android shell arrives with the Android app.";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
    in {
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [
          cargo rustc clippy rustfmt rust-analyzer
          # Desktop app (milestone 4): gtk4-rs + libadwaita
          pkg-config gtk4 libadwaita
        ];
        RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
      };
    };
}
