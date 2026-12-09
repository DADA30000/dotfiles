# System-Level Packages Module
# Keeps strictly what is used from /run/current-system/sw/bin or as PATH in services.
# All user applications & sandboxes are in Home Manager.

{
  pkgs,
  lib,
  inputs,
  listFiles,
  config,
  ...
}:
let
  # ---------------------------------------------------------------------------
  # Helper & Evaluation Utilities
  # ---------------------------------------------------------------------------
  evalNix =
    scope: code:
    (import (builtins.toFile "eval.nix" "{ pkgs, lib ? pkgs.lib, ... } @ scope: with scope; ( ${code} )")) scope;

  evalAndSubstitute =
    {
      string,
      scope ? { },
      openPattern ? "%{{{",
      closePattern ? "}}}",
    }:
    let
      effectiveScope = {
        inherit pkgs lib;
      }
      // scope;
      parts = lib.splitString openPattern string;
      process =
        part:
        let
          sub = lib.splitString closePattern part;
        in
        if builtins.length sub > 1 then
          toString (evalNix effectiveScope (builtins.head sub))
          + builtins.concatStringsSep closePattern (builtins.tail sub)
        else
          openPattern + part;
    in
    builtins.head parts + builtins.concatStringsSep "" (map process (builtins.tail parts));

  stripExtension =
    filename:
    let
      matchResult = builtins.match "(.*)\\.[^.]*" filename;
    in
    if matchResult == null then filename else builtins.head matchResult;

  getExtension =
    filename:
    let
      matchResult = builtins.match ".*\\.([^.]*)" filename;
    in
    if matchResult == null then "" else builtins.head matchResult;

  mkPyApp =
    {
      name,
      src,
      pathDeps ? [ ],
    }:
    pkgs.stdenv.mkDerivation {
      pname = name;
      version = "1.0";
      src = if builtins.isPath src then src else pkgs.writeText "${name}-src" src;
      dontUnpack = true;

      nativeBuildInputs = [
        pkgs.wrapGAppsHook3
        pkgs.gobject-introspection
      ];
      buildInputs = [
        pkgs.gtk3
        pkgs.gsettings-desktop-schemas
        pkgs.adwaita-icon-theme
      ];

      pythonEnv = pkgs.python3.withPackages (ps: [ ps.pygobject3 ]);

      installPhase = ''
        mkdir -p $out/bin
        echo "#!$pythonEnv/bin/python" > $out/bin/${name}
        cat $src >> $out/bin/${name}
        chmod +x $out/bin/${name}
      '';

      preFixup = lib.optionalString (pathDeps != [ ]) ''
        gappsWrapperArgs+=(
          --prefix PATH : "${lib.makeBinPath pathDeps}"
        )
      '';
    };

  gigabyte-laptop-wmi = config.boot.kernelPackages.callPackage (
    {
      stdenv,
      kernel,
      kernelModuleMakeFlags,
    }:
    stdenv.mkDerivation {
      pname = "aorus-laptop";
      version = inputs.gigabyte-laptop-wmi.shortRev;
      src = inputs.gigabyte-laptop-wmi;

      hardeningDisable = [ "pic" ];

      nativeBuildInputs = kernel.moduleBuildDependencies;

      makeFlags = kernelModuleMakeFlags ++ [
        "INSTALL_MOD_PATH=${placeholder "out"}"
        "INSTALL_MOD_DIR=kernel/drivers/platform/x86"
      ];

      buildFlags = [
        "-C"
        "${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
        "M=$(PWD)"
        "modules"
      ];

      installTargets = [ "modules_install" ];

      installFlags = [
        "-C"
        "${kernel.dev}/lib/modules/${kernel.modDirVersion}/build"
        "M=$(PWD)"
      ];

      strictDeps = true;
      __structuredAttrs = true;
    }
  ) { };

  # ---------------------------------------------------------------------------
  # Dynamic Script Handler Processing (stuff/system/packages)
  # Provides: run-exe, cgroup-executioner, hardware-control-daemon,
  # update-cloudflare-dns, sb-run, u, neovide-term, etc.
  # ---------------------------------------------------------------------------
  listDirs = listFiles;
  targetDirs = [ ../../../stuff/system/packages ];
  excludeList = [
    "rust-helpers"
    "u-log-helper.py"
  ];

  uLogHelper = pkgs.writers.writePython3 "u-log-helper" { } (
    builtins.readFile ../../../stuff/system/packages/u-log-helper.py
  );

  rustHelpersPkg = pkgs.rustPlatform.buildRustPackage {
    pname = "system-ui-helpers";
    version = "1.0.0";
    src = ../../../stuff/system/packages/rust-helpers;

    cargoLock.lockFile = ../../../stuff/system/packages/rust-helpers/Cargo.lock;

    RUSTFLAGS = builtins.concatStringsSep " " [
      "-D warnings"
      "-D dead-code"
      "-D unused-imports"
      "-W rust-2024-compatibility"
      "-W future-incompatible"
      "-W nonstandard-style"
      "-C overflow-checks=on"
      "-C link-arg=-Wl,-z,relro,-z,now"
      "-C link-arg=-Wl,-z,noexecstack"
    ];

    nativeBuildInputs = [
      pkgs.pkg-config
      pkgs.wrapGAppsHook4
      pkgs.clippy
      pkgs.rustfmt
    ];

    preBuild = ''
      echo "Checking formatting with rustfmt (system-ui-helpers)..."
      rustfmt --edition 2024 --check src/*.rs src/bin/*.rs

      echo "Running exhaustive clippy hardening analysis (system-ui-helpers)..."
      cargo clippy --all-targets -- \
        -D warnings \
        -D dead-code \
        -D unused-imports \
        -W clippy::all \
        -W clippy::correctness \
        -W clippy::suspicious \
        -W clippy::complexity \
        -W clippy::perf \
        -W clippy::style \
        -W clippy::pedantic \
        -W clippy::nursery \
        -W clippy::clone_on_ref_ptr \
        -W clippy::dbg_macro \
        -W clippy::todo \
        -W clippy::unimplemented \
        -W clippy::rc_buffer \
        -W clippy::mutex_atomic \
        -W clippy::mem_forget \
        -W clippy::manual_assert \
        -W rust-2024-compatibility \
        -W future-incompatible \
        -W nonstandard-style
    '';

    buildInputs = [
      pkgs.gtk4
      pkgs.gdk-pixbuf
      pkgs.glib
      pkgs.pango
      pkgs.cairo
    ];
  };

  handlers = {
    sh =
      path:
      pkgs.writeShellScriptBin (stripExtension (baseNameOf path)) (evalAndSubstitute {
        string = builtins.readFile path;
        scope = { inherit uLogHelper; };
      });
    py =
      path:
      pkgs.writers.writePython3Bin (stripExtension (baseNameOf path)) { } (evalAndSubstitute {
        string = builtins.readFile path;
      });
    rs = (
      path:
      (pkgs.pkgsStatic.stdenv.mkDerivation rec {
        pname = "${stripExtension (baseNameOf path)}";
        name = pname;
        dontUnpack = true;
        src = pkgs.writeTextFile {
          name = pname;
          text = (
            evalAndSubstitute {
              string = builtins.readFile path;
              scope = { inherit config; };
            }
          );
        };

        nativeBuildInputs = [
          pkgs.pkgsStatic.rustc
          pkgs.clippy
          pkgs.rustfmt
        ];

        buildPhase = ''
          rustfmt --edition 2024 --check "$src"
          clippy-driver --edition 2024 \
            -D warnings \
            -W clippy::all \
            -W clippy::correctness \
            -W clippy::suspicious \
            -W clippy::complexity \
            -W clippy::perf \
            -W clippy::style \
            -W clippy::pedantic \
            -W clippy::nursery \
            -W clippy::clone_on_ref_ptr \
            -W clippy::dbg_macro \
            -W clippy::todo \
            -W clippy::unimplemented \
            -W clippy::rc_buffer \
            -W clippy::mutex_atomic \
            -W clippy::mem_forget \
            -W clippy::manual_assert \
            -W rust-2024-compatibility \
            -W future-incompatible \
            -W nonstandard-style \
            "$src" --emit=metadata -o lint_check.rmeta
          rm -f lint_check.rmeta
          rustc --edition 2024 \
            --target x86_64-unknown-linux-musl \
            -D warnings \
            -D dead-code \
            -D unused-imports \
            -C target-feature=+crt-static \
            -C linker=$CC \
            -C overflow-checks=on \
            -C link-arg=-Wl,-z,relro,-z,now \
            -C link-arg=-Wl,-z,noexecstack \
            -C opt-level=3 \
            -C lto=fat \
            -C codegen-units=1 \
            -C panic=abort \
            -C strip=symbols \
            -O "$src" -o ${pname}
        '';

        installPhase = ''
          mkdir -p $out/bin
          install -m 0755 ${pname} $out/bin/${pname}
        '';
      }).overrideAttrs
        { meta.priority = 4; }
    );
    c =
      path:
      pkgs.pkgsStatic.stdenv.mkDerivation rec {
        pname = "${stripExtension (baseNameOf path)}";
        name = pname;
        dontUnpack = true;

        buildPhase = ''
          $CC -O2 -Wall -Wextra -Werror ${path} -o ${pname}
        '';

        installPhase = ''
          mkdir -p $out/bin
          install -m 0755 ${pname} $out/bin/${pname}
        '';
      };
  };

  allPaths = listDirs targetDirs;

  filteredPaths = builtins.filter (
    path:
    let
      name = baseNameOf path;
    in
    !builtins.elem name excludeList
  ) allPaths;

  scripts = builtins.listToAttrs (
    map (
      path:
      let
        name = baseNameOf path;
        ext = getExtension name;
      in
      if builtins.hasAttr ext handlers then
        {
          inherit name;
          value = (builtins.getAttr ext handlers) path;
        }
      else
        throw "Error: No extension handler matched for '${name}' (extension: '${ext}') at path '${toString path}'."
    ) filteredPaths
  );

  system-package-list = builtins.attrValues scripts;

  extra-paths = [
    "/share/zsh"
    "/share/xdg-desktop-portal"
    "/share/applications"
  ];
in
{
  options.scripts = lib.mkOption {
    type = lib.types.attrsOf lib.types.package;
    default = scripts;
    description = "Compiled script packages from stuff/system/packages keyed by filename.";
  };

  config = {
    nixpkgs.config.permittedInsecurePackages = [
      pkgs.ventoy-full-gtk.name
    ];

    _module.args = {
      inherit
        evalAndSubstitute
        mkPyApp
        scripts
        rustHelpersPkg
        ;
    };

    # Export helpers to Home Manager
    home-manager.sharedModules = [
      {
        config._module.args = {
          inherit
            evalAndSubstitute
            mkPyApp
            scripts
            rustHelpersPkg
            ;
        };
      }
    ];

    environment = {
      defaultPackages = [ ];
      pathsToLink = extra-paths;
      systemPackages = system-package-list ++ [
        rustHelpersPkg
      ];
    };

    boot.extraModulePackages = [
      gigabyte-laptop-wmi
    ];
  };
}
