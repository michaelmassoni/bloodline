{
  description = "Bloodline: dev shells (Rust + GTK4/libadwaita; Android SDK/NDK) and the desktop package.";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  # Rust with the Android targets' standard libraries, for the Android shell only.
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };

      # The Android SDK is unfree and needs its licence accepted. Only the Android shell uses
      # this package set; the desktop shell and package stay free.
      androidPkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
        config = {
          allowUnfree = true;
          android_sdk.accept_license = true;
        };
      };
      buildToolsVersion = "37.0.0";
      ndkVersion = "29.0.14206865";
      androidSdk = (androidPkgs.androidenv.composeAndroidPackages {
        platformVersions = [ "37.1" ];
        buildToolsVersions = [ buildToolsVersion ];
        includeNDK = true;
        ndkVersions = [ ndkVersion ];
        includeEmulator = false;
        includeSystemImages = false;
      }).androidsdk;
      androidRust = androidPkgs.rust-bin.stable.latest.default.override {
        extensions = [ "rust-src" "clippy" "rustfmt" ];
        targets = [
          "aarch64-linux-android"
          "armv7-linux-androideabi"
          "x86_64-linux-android"
        ];
      };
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

      # `nix develop .#android`, then `cd android && gradle assembleDebug`.
      devShells.${system} = {
        android = androidPkgs.mkShell {
          packages = [
            androidRust
            androidSdk
            androidPkgs.cargo-ndk
            androidPkgs.gradle_9
            androidPkgs.jdk17
          ];
          ANDROID_HOME = "${androidSdk}/libexec/android-sdk";
          # The deprecated name too, pointing at the same SDK: the Android Gradle plugin refuses
          # to build when an inherited one (GitHub's runners set it) names a different SDK.
          ANDROID_SDK_ROOT = "${androidSdk}/libexec/android-sdk";
          ANDROID_NDK_HOME = "${androidSdk}/libexec/android-sdk/ndk/${ndkVersion}";
          JAVA_HOME = androidPkgs.jdk17.home;
          # The Android Gradle plugin downloads a prebuilt aapt2 that can't run on NixOS; use the
          # SDK's patched one instead.
          GRADLE_OPTS = "-Dorg.gradle.project.android.aapt2FromMavenOverride=${androidSdk}/libexec/android-sdk/build-tools/${buildToolsVersion}/aapt2";
        };

        default = pkgs.mkShell {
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
    };
}
