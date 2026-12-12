{
  pkgs,
  lib,
  inputs,
  osConfig,
  config,
  mkSandbox,
  staticBwrap,
  zypakPkg,
  ...
}:
let
  fixPrism =
    pkg:
    pkgs.symlinkJoin {
      inherit (pkg) name;
      paths = [ pkg ];
      nativeBuildInputs = [ pkgs.makeWrapper ];
      postBuild = ''
        rm $out/bin/prismlauncher
        makeWrapper ${pkg}/bin/prismlauncher $out/bin/prismlauncher \
          --run '
            CONF_DIR="$XDG_DATA_HOME/PrismLauncher"
            CONF="$CONF_DIR/prismlauncher.cfg"
            GEOM="\"AdnQywADAAAAAAAAAAAAAAAABDYAAAO/AAAAAAAAAAD////+/////gAAAAACAAAABkAAAAAAAAAAAAAABDYAAAO/\""
            mkdir -p "$CONF_DIR"
            if [ ! -f "$CONF" ]; then
              echo "MainWindowGeometry=$GEOM" > "$CONF"
            else
              sed -i "s|^MainWindowGeometry=.*|MainWindowGeometry=$GEOM|" "$CONF"
            fi
          '
      '';
    };

  # ---------------------------------------------------------------------------
  # Sandboxed Applications
  # ---------------------------------------------------------------------------
  toneLibGFXSandbox = mkSandbox {
    x11 = "sandboxed";
    appId = "net.tonelib.GFX";
    network = "sandboxed";
    pipewire = "sandboxed";
    pulse = "sandboxed";
    microphone = "portal";
    gpu = true;
    package = pkgs.symlinkJoin {
      name = "tonelib-gfx-wrapped";
      paths = [ pkgs.tonelib-gfx ];
      nativeBuildInputs = [ pkgs.makeWrapper ];
      postBuild = ''
        rm $out/bin/ToneLib-GFX
        makeWrapper ${osConfig.services.pipewire.package.jack}/bin/pw-jack $out/bin/ToneLib-GFX \
          --add-flags "${pkgs.tonelib-gfx}/bin/ToneLib-GFX"
        mv $out/share/applications/ToneLib-GFX.desktop $out/share/applications/net.tonelib.GFX.desktop
      '';
    };
  };

  aistudio2apiSandbox = mkSandbox rec {
    appId = "io.github.mag1cfall.aistudio2api";
    package = aistudio2apiPkg;
    network = "sandboxed";
    gpu = true;
    wayland.mode = "sandboxed";
    bridges = [
      "to:127.0.0.1:2048"
      "from:127.0.0.1:2080"
    ];
    additional_outside_commands = ''
      SANDBOX_HOME="$HOME/.nixpak/${appId}/home"
      SANDBOX_CFG_REL="''${XDG_CONFIG_HOME#"$HOME/"}"
      SANDBOX_CACHE_REL="''${XDG_CACHE_HOME#"$HOME/"}"
      SANDBOX_CFG="$SANDBOX_HOME/$SANDBOX_CFG_REL/AIStudio2API"
      SANDBOX_CACHE="$SANDBOX_HOME/$SANDBOX_CACHE_REL/AIStudio2API"
      mkdir -p "$SANDBOX_HOME/$SANDBOX_CFG_REL" "$SANDBOX_HOME/$SANDBOX_CACHE_REL" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
      if [ -d "$XDG_CONFIG_HOME/AIStudio2API" ] && [ ! -L "$XDG_CONFIG_HOME/AIStudio2API" ]; then
        if [ ! -e "$SANDBOX_CFG" ]; then
          mv "$XDG_CONFIG_HOME/AIStudio2API" "$SANDBOX_CFG"
        else
          rm -rf "$XDG_CONFIG_HOME/AIStudio2API.pre-sandbox"
          mv "$XDG_CONFIG_HOME/AIStudio2API" "$XDG_CONFIG_HOME/AIStudio2API.pre-sandbox"
        fi
      fi
      if [ -d "$XDG_CACHE_HOME/AIStudio2API" ] && [ ! -L "$XDG_CACHE_HOME/AIStudio2API" ]; then
        rm -rf "$XDG_CACHE_HOME/AIStudio2API.pre-sandbox"
        mv "$XDG_CACHE_HOME/AIStudio2API" "$XDG_CACHE_HOME/AIStudio2API.pre-sandbox"
      fi
      mkdir -p "$SANDBOX_CFG" "$SANDBOX_CACHE"
      rm -f "$SANDBOX_CFG/webkit2gtk-4.1"
      ln -sfn "$SANDBOX_CFG" "$XDG_CONFIG_HOME/AIStudio2API"
      ln -sfn "$SANDBOX_CACHE" "$XDG_CACHE_HOME/AIStudio2API"
    '';
  };

  geminiWeb2ApiSandbox = mkSandbox rec {
    appId = "com.mag1cfall.geminiweb2api";
    package = geminiWeb2ApiPkg;
    network = "sandboxed";
    gpu = true;
    wayland.mode = "sandboxed";
    x11 = "sandboxed";
    dbus.owns = [ "com.mag1cfall.gemini-web2api.*" ];
    bridges = [
      "to:127.0.0.1:8007"
      "from:127.0.0.1:2080"
    ];
    additional_outside_commands = ''
      SANDBOX_HOME="$HOME/.nixpak/${appId}/home"
      SANDBOX_CFG_REL="''${XDG_CONFIG_HOME#"$HOME/"}"
      SANDBOX_CFG="$SANDBOX_HOME/$SANDBOX_CFG_REL/Gemini-Web2API"
      mkdir -p "$SANDBOX_HOME/$SANDBOX_CFG_REL" "$XDG_CONFIG_HOME"
      if [ -d "$XDG_CONFIG_HOME/Gemini-Web2API" ] && [ ! -L "$XDG_CONFIG_HOME/Gemini-Web2API" ]; then
        if [ ! -e "$SANDBOX_CFG" ]; then
          mv "$XDG_CONFIG_HOME/Gemini-Web2API" "$SANDBOX_CFG"
        else
          rm -rf "$XDG_CONFIG_HOME/Gemini-Web2API.pre-sandbox"
          mv "$XDG_CONFIG_HOME/Gemini-Web2API" "$XDG_CONFIG_HOME/Gemini-Web2API.pre-sandbox"
        fi
      fi
      mkdir -p "$SANDBOX_CFG"
      ln -sfn "$SANDBOX_CFG" "$XDG_CONFIG_HOME/Gemini-Web2API"
    '';
  };

  antigravity2apiSandbox = mkSandbox rec {
    appId = "com.mag1cfall.antigravity2api";
    package = antigravity2apiPkg;
    network = "sandboxed";
    gpu = true;
    wayland.mode = "sandboxed";
    x11 = "sandboxed";
    bridges = [
      "to:127.0.0.1:8017"
      "from:127.0.0.1:2080"
    ];
    additional_outside_commands = ''
      SANDBOX_HOME="$HOME/.nixpak/${appId}/home"
      SANDBOX_CFG_REL="''${XDG_CONFIG_HOME#"$HOME/"}"
      SANDBOX_CFG="$SANDBOX_HOME/$SANDBOX_CFG_REL/Antigravity2API"
      mkdir -p "$SANDBOX_HOME/$SANDBOX_CFG_REL" "$XDG_CONFIG_HOME"
      if [ -d "$XDG_CONFIG_HOME/Antigravity2API" ] && [ ! -L "$XDG_CONFIG_HOME/Antigravity2API" ]; then
        if [ ! -e "$SANDBOX_CFG" ]; then
          mv "$XDG_CONFIG_HOME/Antigravity2API" "$SANDBOX_CFG"
        else
          rm -rf "$XDG_CONFIG_HOME/Antigravity2API.pre-sandbox"
          mv "$XDG_CONFIG_HOME/Antigravity2API" "$XDG_CONFIG_HOME/Antigravity2API.pre-sandbox"
        fi
      fi
      mkdir -p "$SANDBOX_CFG"
      ln -sfn "$SANDBOX_CFG" "$XDG_CONFIG_HOME/Antigravity2API"
    '';
  };

  prismLauncherSandbox = mkSandbox rec {
    appId = "org.prismlauncher.PrismLauncher";
    network = "singbox";
    pulse = "sandboxed";
    wayland.mode = "sandboxed";
    x11 = "sandboxed";
    gpu = true;
    dbus.talks = [ "com.feralinteractive.GameMode" ];
    seccomp.arch.x86_64.deny.log.eperm = [ "fchown" ];
    binds = {
      mkdir = [
        "$XDG_CONFIG_HOME/openvr"
        "$XDG_CONFIG_HOME/openxr"
        "$XDG_RUNTIME_DIR/wivrn"
      ];
      ro = [
        "$XDG_CONFIG_HOME/openvr"
        "$XDG_CONFIG_HOME/openxr"
        "$XDG_RUNTIME_DIR/wivrn"
      ];
    };
    additional_outside_commands = ''
      ln -sf "$HOME/.nixpak/${appId}/home/''${XDG_DATA_HOME#"$HOME/"}/PrismLauncher" "$XDG_DATA_HOME/PrismLauncher"
    '';
    package = fixPrism (
      pkgs.prismlauncher.override {
        prismlauncher-unwrapped = pkgs.prismlauncher-unwrapped.overrideAttrs (prev: {
          patches = prev.patches or [ ] ++ [ ../../../stuff/patches/prismlauncher.patch ];
        });
      }
    );
  };

  discordSandbox = mkSandbox rec {
    appId = "com.discordapp.Discord";
    network = "singbox";
    pulse = "sandboxed";
    microphone = "portal";
    stream_audio = "portal";
    wayland.mode = "sandboxed";
    gpu = true;
    webcam = "portal";
    share_pid = true;
    flatpak_portal = true;
    seccomp.arch.x86_64.allow = [ "capset" ];
    binds.rw = [ "$XDG_CONFIG_HOME/Vencord" ];
    additional_outside_commands = ''
      ln -sf "$HOME/.nixpak/${appId}/home/''${XDG_CONFIG_HOME#"$HOME/"}/discord" "$XDG_CONFIG_HOME/discord"
      ln -sf "$XDG_RUNTIME_DIR/.nixpak/${appId}/runtime/discord-ipc-0" "$XDG_RUNTIME_DIR/discord-ipc-0"
    '';
    package =
      let
        discordWithVencord = pkgs.discord.override {
          withVencord = true;
          vencord = pkgs.vencord.overrideAttrs (
            finalAttrs: prevAttrs: {
              version = (builtins.fromJSON (builtins.readFile "${inputs.vencord}/package.json")).version;
              src = inputs.vencord // {
                owner = "Vendicated";
                repo = "Vencord";
                tag = finalAttrs.version;
              };

              pnpmDeps = prevAttrs.pnpmDeps.overrideAttrs {
                inherit (finalAttrs) src;
                outputHash = "sha256-/cnY+wj2/oHohUwf7zUHsE4aWI8YdhBNO8jSVuvQH+M=";
                name = "${prevAttrs.pname}-pnpm-deps-${
                  builtins.substring 0 12 (builtins.hashFile "sha256" "${inputs.vencord}/pnpm-lock.yaml")
                }";
              };
            }
          );
        };
      in
      discordWithVencord.override {
        unwrappedDiscord = discordWithVencord.unwrappedDiscord.overrideAttrs (old: {
          postInstall = (old.postInstall or "") + ''
            substituteInPlace $out/opt/Discord/Discord \
              --replace-fail \
                "exec -a \"\$0\" \"$out/opt/Discord/.Discord-wrapped\"" \
                "exec ${zypakPkg}/bin/zypak-wrapper \"$out/opt/Discord/.Discord-wrapped\""
          '';
        });
      };
  };

  sounduxSandbox = mkSandbox {
    appId = "io.github.Soundux";
    network = "sandboxed";
    pulse = "passthrough";
    pipewire = "passthrough";
    wayland.mode = "sandboxed";
    gpu = true;
    package = sounduxPkg;
    binds = {
      mkdir = [ "$HOME/Music/Soundux" ];
      rw = [ "$HOME/Music/Soundux" ];
    };
  };

  ayugramDesktopSandbox = mkSandbox rec {
    appId = "com.ayugram.desktop";
    network = "singbox";
    pulse = "sandboxed";
    microphone = "portal";
    stream_audio = "portal";
    wayland.mode = "sandboxed";
    gpu = true;
    webcam = "portal";
    dbus.owns = [
      "com.ayugram.desktop"
      "com.ayugram.desktop.*"
    ];
    additional_outside_commands = ''
      ln -sf "$HOME/.nixpak/${appId}/home/''${XDG_DATA_HOME#"$HOME/"}/AyuGramDesktop" "$XDG_DATA_HOME/AyuGramDesktop"
    '';
    package = pkgs.symlinkJoin {
      name = "ayugram-desktop-patched";
      paths = [ pkgs.ayugram-desktop ];
      postBuild = ''
        rm -f $out/share/applications/com.ayugram.desktop.desktop
        cp ${pkgs.ayugram-desktop}/share/applications/com.ayugram.desktop.desktop $out/share/applications/com.ayugram.desktop.desktop
        chmod u+w $out/share/applications/com.ayugram.desktop.desktop
        substituteInPlace $out/share/applications/com.ayugram.desktop.desktop \
          --replace-fail "DBusActivatable=true" "DBusActivatable=false"
      '';
    };
  };

  enteAuthSandbox = mkSandbox {
    appId = "io.ente.auth";
    network = "sandboxed";
    wayland.mode = "sandboxed";
    gpu = true;
    dbus.owns = [ "io.ente.auth" ];
    package = pkgs.ente-auth;
  };

  steamExtraPackages = [
    pkgs.glib
    pkgs.gtk3
    pkgs.libX11
    pkgs.libgdiplus
    pkgs.fontconfig
    pkgs.attr
    pkgs.libXcursor
    pkgs.libXinerama
    pkgs.libXScrnSaver
    pkgs.libXi
    pkgs.nss
    pkgs.nspr
    pkgs.atk
    pkgs.at-spi2-atk
    pkgs.libdrm
    pkgs.libGL
    pkgs.libXcomposite
    pkgs.libXdamage
    pkgs.libXrandr
    pkgs.libXext
    pkgs.libXfixes
    pkgs.mesa
    pkgs.libva
    pkgs.protontricks
  ];

  steamExtraLibraries = [
    "/mnt/data-nvme/${config.home.username}/SteamLibrary"
    "/mnt/data-hdd/${config.home.username}/SteamLibrary"
  ];

  steamSandbox =
    let
      appId = "com.valvesoftware.Steam";
      homeDir = config.home.homeDirectory;
      xdgDataHome = config.xdg.dataHome;
      sandboxHome = "${homeDir}/.nixpak/${appId}/home";
      sandboxedDataHome = "${sandboxHome}${lib.removePrefix homeDir xdgDataHome}";
      layerDir = "${sandboxedDataHome}/vulkan/implicit_layer.d";

      overriddenSteam = pkgs.steam.override {
        privateTmp = false;
        extraPkgs = _: steamExtraPackages;
      };

      jsonFormat = pkgs.formats.json { };

      mkSteamOverlayLayer =
        {
          fileArch,
          layerArch,
          rtDir,
        }:
        jsonFormat.generate "steamoverlay_${fileArch}.json" {
          file_format_version = "1.0.0";
          layer = {
            name = "VK_LAYER_VALVE_steam_overlay_${layerArch}";
            type = "GLOBAL";
            library_path = "${xdgDataHome}/Steam/${rtDir}/steamoverlayvulkanlayer.so";
            api_version = "1.3.207";
            implementation_version = "1";
            description = "Steam Overlay Layer";
            enable_environment = {
              ENABLE_VK_LAYER_VALVE_steam_overlay_1 = "1";
            };
            disable_environment = {
              DISABLE_VK_LAYER_VALVE_steam_overlay_1 = "1";
            };
          };
        };

      overlayJson64 = mkSteamOverlayLayer {
        fileArch = "x86_64";
        layerArch = "64";
        rtDir = "steamrt64";
      };

      overlayJson32 = mkSteamOverlayLayer {
        fileArch = "i386";
        layerArch = "32";
        rtDir = "steamrt32";
      };

      sandboxed = mkSandbox {
        inherit appId;
        network = "sandboxed";
        microphone = "portal";
        pulse = "sandboxed";
        gpu = true;
        wayland.mode = "sandboxed";
        gamepad = true;
        landlock = false;
        x11 = "sandboxed";
        share_pid = true;
        flatpak_portal = true;
        seccomp.arch =
          let
            steamCommonAllow = [
              "capset"
              "@10:ptrace"
              "process_vm_readv"
              "process_vm_writev"
              "modify_ldt"
              "personality"
              "userfaultfd"
            ];
          in
          {
            x86_64.allow = steamCommonAllow;
            x86 = {
              enable = true;
              allow = steamCommonAllow ++ [ "ipc" ];
            };
          };
        dbus = {
          owns = [ "com.steampowered.*" ];
          talks = [ "com.feralinteractive.GameMode" ];
        };
        binds = {
          mkdir = [
            "$XDG_CONFIG_HOME/openvr"
            "$XDG_CONFIG_HOME/openxr"
            "$XDG_RUNTIME_DIR/wivrn"
          ];
          ro = [
            "$XDG_CONFIG_HOME/openvr"
            "$XDG_CONFIG_HOME/openxr"
            "$XDG_RUNTIME_DIR/wivrn"
            "/sys/class"
            "/sys/bus"
            "/sys/dev"
            "/sys/devices"
            "/sys/block"
            "/run/udev"
          ];
          rw = steamExtraLibraries;
        };
        bridges = [ "to:127.0.0.1:[57343,27060]" ];
        additional_outside_commands = ''
          mkdir -p \
            ${lib.escapeShellArg homeDir} \
            ${lib.escapeShellArg "${xdgDataHome}/vulkan"} \
            ${lib.escapeShellArg layerDir}

          rm -f ${lib.escapeShellArg layerDir}/steamfossilize_*.json

          ln -sfn ${overlayJson64} ${lib.escapeShellArg "${layerDir}/steamoverlay_x86_64.json"}
          ln -sfn ${overlayJson32} ${lib.escapeShellArg "${layerDir}/steamoverlay_i386.json"}

          ln -sfn ${lib.escapeShellArg "${sandboxHome}/.steam"} ${lib.escapeShellArg "${homeDir}/.steam"}
          ln -sfn ${lib.escapeShellArg "${sandboxedDataHome}/Steam"} ${lib.escapeShellArg "${xdgDataHome}/Steam"}
          ln -sfn ${lib.escapeShellArg layerDir} ${lib.escapeShellArg "${xdgDataHome}/vulkan/implicit_layer.d"}

          ${pkgs.python3}/bin/python3 ${../../../stuff/home/steam/sync-steam-libraries.py} ${lib.escapeShellArgs steamExtraLibraries}
        '';
        package = overriddenSteam;
      };
    in
    sandboxed
    // {
      override = attrs: (sandboxed.override attrs) // { inherit (overriddenSteam) run; };
      inherit (overriddenSteam) run;
    };

  # ---------------------------------------------------------------------------
  # Custom Derivations & Overrides
  # ---------------------------------------------------------------------------
  aistudio2apiPkg =
    let
      src = inputs.aistudio2api;
      version = src.shortRev or "unstable";
      spidermonkeyVersion =
        let
          m = builtins.match ".*SPIDERMONKEY:[[:space:]]*([^[:space:]\r\n]+).*" (
            builtins.readFile "${src}/.github/actions/static-libraries/action.yml"
          );
        in
        if m != null then
          builtins.head m
        else
          throw "Failed to parse SPIDERMONKEY version from .github/actions/static-libraries/action.yml";
      targetArch = pkgs.stdenv.hostPlatform.go.GOARCH;

      spidermonkey = pkgs.fetchzip {
        name = "spidermonkey-${spidermonkeyVersion}-linux-${targetArch}-gnu";
        url = "https://github.com/Mag1cFall/firefox/releases/download/${spidermonkeyVersion}/spidermonkey-${spidermonkeyVersion}-linux-${targetArch}-gnu.tar.gz";
        hash = "sha256-eKkmVQe8+qb9Tk4TcBoe6cq2n/MbJ99T6axSnkrwKCs=";
        stripRoot = false;
      };

      webDist = pkgs.buildNpmPackage {
        pname = "aistudio2api-web";
        inherit version src;

        npmDeps = pkgs.importNpmLock {
          npmRoot = "${src}/web";
          package = removeAttrs (lib.importJSON "${src}/web/package.json") [ "overrides" ];
          packageLock = lib.importJSON "${src}/web/package-lock.json";
        };
        npmConfigHook = pkgs.importNpmLock.npmConfigHook;
        npmFlags = [ "--legacy-peer-deps" ];

        postPatch = ''
          cd web
        '';

        preBuild = ''
          for dart in node_modules/sass-embedded-*/dart-sass/src/dart; do
            if [ -f "$dart" ]; then
              chmod +w "$dart"
              patchelf --set-interpreter "$(cat $NIX_CC/nix-support/dynamic-linker)" "$dart"
            fi
          done
        '';

        nodejs = pkgs.nodejs_22;

        installPhase = ''
          runHook preInstall
          mkdir -p $out
          cp -r ../internal/webui/dist/* $out/
          runHook postInstall
        '';
      };

      aistudio2apiBin = pkgs.buildGoModule {
        pname = "aistudio2api";
        inherit version src;

        vendorHash = "sha256-WRe8IoYaJ91eEv8RyPLxTzHvGaJr09KVyzjGvKUCXbQ=";
        overrideModAttrs = _: {
          name = "aistudio2api-go-modules-${
            builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.mod")
          }-${builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.sum")}";
        };

        subPackages = [ "cmd/aistudio2api" ];
        tags = [
          "desktop"
          "production"
          "gtk3"
        ];
        ldflags = [
          "-s"
          "-w"
          "-X github.com/Mag1cFall/AIStudio2API/internal/app.version=${version}"
          "-X github.com/Mag1cFall/AIStudio2API/internal/app.managedBy=Nix"
        ];
        doCheck = false;

        nativeBuildInputs = [
          pkgs.pkg-config
          pkgs.wrapGAppsHook3
        ];

        buildInputs = [
          pkgs.gtk3
          pkgs.webkitgtk_4_1
          pkgs.pkgsStatic.libwebp
        ];

        env = {
          CGO_ENABLED = "1";
          CGO_CPPFLAGS = "-I${spidermonkey}/include";
          CGO_LDFLAGS = "-L${spidermonkey}/lib";
        };

        postConfigure = ''
          rm -rf internal/webui/dist
          cp -r ${webDist} internal/webui/dist
        '';

        postInstall = ''
          install -Dm644 build/linux/aistudio2api.desktop $out/share/applications/aistudio2api.desktop
          install -Dm644 build/appicon.png $out/share/icons/hicolor/256x256/apps/aistudio2api.png
        '';
      };

      # FHS runner so runtime-downloaded Camoufox (isolated login / camoufox backend) executes without patchelf
      aistudio2apiFhs = pkgs.buildFHSEnv {
        name = "aistudio2api";
        targetPkgs = pkgs: [
          pkgs.cacert
          pkgs.gtk3
          pkgs.glib
          pkgs.pango
          pkgs.cairo
          pkgs.gdk-pixbuf
          pkgs.atk
          pkgs.at-spi2-atk
          pkgs.alsa-lib
          pkgs.libxkbcommon
          pkgs.libx11
          pkgs.libxcomposite
          pkgs.libxdamage
          pkgs.libxext
          pkgs.libxfixes
          pkgs.libxrandr
          pkgs.libxrender
          pkgs.libxtst
          pkgs.libxcb
          pkgs.libxt
          pkgs.nspr
          pkgs.nss
          pkgs.dbus
          pkgs.libglvnd
          pkgs.libgbm
          pkgs.mesa
          pkgs.ffmpeg
          pkgs.cups
          pkgs.libdrm
          pkgs.udev
          pkgs.fontconfig
          pkgs.freetype
          pkgs.zlib
          pkgs.libgpg-error
          pkgs.stdenv.cc.cc.lib
        ];
        runScript = "${aistudio2apiBin}/bin/aistudio2api";
      };

      aistudio2apiAssets = pkgs.runCommand "aistudio2api-assets" { } ''
        mkdir -p $out/share
        cp -r ${aistudio2apiBin}/share/* $out/share/
      '';
    in
    (pkgs.symlinkJoin {
      name = "aistudio2api-${version}";
      paths = [
        aistudio2apiFhs
        aistudio2apiAssets
      ];
    })
    // {
      inherit (aistudio2apiFhs) fhsenv;
    };

  geminiWeb2ApiPkg =
    let
      src = inputs.gemini-web2api;
      version = src.shortRev or "unstable";

      webDist = pkgs.stdenv.mkDerivation {
        pname = "gemini-web2api-web";
        inherit version src;

        pnpmRoot = "web";

        nativeBuildInputs = [
          pkgs.nodejs_22
          pkgs.pnpmConfigHook
          pkgs.pnpm_11
        ];

        pnpmDeps = pkgs.fetchPnpmDeps {
          pname = "gemini-web2api-web-${
            builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/web/pnpm-lock.yaml")
          }";
          inherit version;
          src = "${src}/web";
          pnpm = pkgs.pnpm_11;
          fetcherVersion = 5;
          hash = "sha256-i9iwwTjzTouBRTHU08Kx+eMDjJ5j96PqDQPP4xSJ+UM=";
        };

        buildPhase = ''
          runHook preBuild
          pnpm --dir web run build
          runHook postBuild
        '';

        installPhase = ''
          runHook preInstall
          cp -r internal/webui/dist $out
          runHook postInstall
        '';
      };
      geminiWeb2ApiBin =
        (pkgs.buildGoModule.override {
          go = pkgs.go.overrideAttrs (_: rec {
            version = "1.27.4";
            src = pkgs.fetchurl {
              url = "https://go.dev/dl/go${version}.src.tar.gz";
              sha256 = "73cfb8571aec0c01177687db87163d46aa20e9779672772891aa17654d9a6099";
            };
          });
        })
          {
            pname = "gemini-web2api";
            inherit version src;

            patches = [ ../../../stuff/patches/gemini-web2api-chunk-long-prompt.patch ];

            vendorHash = "sha256-Momz8ZnfRb7JRl3INEZW1dnk9VuGi2OpUZ40da0Wjmc=";
            overrideModAttrs = _: {
              name = "gemini-web2api-go-modules-${
                builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.mod")
              }-${builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.sum")}";
            };

            subPackages = [ "cmd/gemini-web2api" ];
            tags = [
              "desktop"
              "production"
              "gtk3"
              "nomsgpack"
            ];
            ldflags = [
              "-s"
              "-w"
              "-X github.com/Mag1cFall/Gemini-Web2API/internal/app.version=${version}"
            ];
            doCheck = false;

            nativeBuildInputs = [
              pkgs.pkg-config
              pkgs.wrapGAppsHook3
            ];

            buildInputs = [
              pkgs.gtk3
              pkgs.webkitgtk_4_1
            ];

            postConfigure = ''
              rm -rf internal/webui/dist
              cp -r ${webDist} internal/webui/dist
            '';

            postInstall = ''
              install -Dm644 internal/desktop/icon.png $out/share/icons/hicolor/256x256/apps/gemini-web2api.png
              mkdir -p $out/share/applications
              cat << 'DESKTOP' > $out/share/applications/gemini-web2api.desktop
              [Desktop Entry]
              Version=1.0
              Name=Gemini-Web2API
              Comment=Gemini Web to OpenAI, Anthropic and Gemini compatible API
              Exec=gemini-web2api
              Terminal=false
              Type=Application
              Icon=gemini-web2api
              Categories=Network;Development;
              StartupWMClass=gemini-web2api
              DESKTOP
            '';
          };

      geminiFhs = pkgs.buildFHSEnv {
        name = "gemini-web2api";
        targetPkgs = pkgs: [
          pkgs.cacert
          pkgs.gtk3
          pkgs.glib
          pkgs.pango
          pkgs.cairo
          pkgs.gdk-pixbuf
          pkgs.atk
          pkgs.at-spi2-atk
          pkgs.alsa-lib
          pkgs.libxkbcommon
          pkgs.libx11
          pkgs.libxcomposite
          pkgs.libxdamage
          pkgs.libxext
          pkgs.libxfixes
          pkgs.libxrandr
          pkgs.libxrender
          pkgs.libxtst
          pkgs.libxcb
          pkgs.libxt
          pkgs.nspr
          pkgs.nss
          pkgs.dbus
          pkgs.libglvnd
          pkgs.libgbm
          pkgs.mesa
          pkgs.ffmpeg
          pkgs.cups
          pkgs.libdrm
          pkgs.udev
          pkgs.fontconfig
          pkgs.freetype
          pkgs.zlib
          pkgs.libgpg-error
          pkgs.stdenv.cc.cc.lib
        ];
        runScript = "${geminiWeb2ApiBin}/bin/gemini-web2api";
      };

      geminiAssets = pkgs.runCommand "gemini-web2api-assets" { } ''
        mkdir -p $out/share
        cp -r ${geminiWeb2ApiBin}/share/* $out/share/
      '';
    in
    (pkgs.symlinkJoin {
      name = "gemini-web2api-${version}";
      paths = [
        geminiFhs
        geminiAssets
      ];
    })
    // {
      inherit (geminiFhs) fhsenv;
    };

  antigravity2apiPkg =
    let
      src = inputs.antigravity2api;
      version = src.shortRev or "unstable";

      webDist = pkgs.stdenv.mkDerivation {
        pname = "antigravity2api-web";
        inherit version src;

        pnpmRoot = "web";

        nativeBuildInputs = [
          pkgs.nodejs_22
          pkgs.pnpmConfigHook
          pkgs.pnpm_11
        ];

        pnpmDeps = pkgs.fetchPnpmDeps {
          pname = "antigravity2api-web-${
            builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/web/pnpm-lock.yaml")
          }";
          inherit version;
          src = "${src}/web";
          pnpm = pkgs.pnpm_11;
          fetcherVersion = 5;
          hash = "sha256-7y8Nx2zNzdfsfAgdOy81XG8gbbwOlC5qLo9UWuvElH4=";
        };

        buildPhase = ''
          runHook preBuild
          pnpm --dir web run build
          runHook postBuild
        '';

        installPhase = ''
          runHook preInstall
          cp -r internal/webui/dist $out
          runHook postInstall
        '';
      };

      antigravity2apiBin = pkgs.buildGoModule {
        pname = "antigravity2api";
        inherit version src;

        proxyVendor = true;
        vendorHash = "sha256-bFxyAUhkO/sQq7EnsPWQzl7az/9Bv6ot5Yhdp5uufcI=";

        overrideModAttrs = _: {
          name = "antigravity2api-go-modules-${
            builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.mod")
          }-${builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.sum")}";
        };

        subPackages = [ "cmd/antigravity2api" ];
        tags = [
          "desktop"
          "production"
          "gtk3"
        ];
        ldflags = [
          "-s"
          "-w"
        ];
        doCheck = false;

        nativeBuildInputs = [
          pkgs.pkg-config
          pkgs.wrapGAppsHook3
        ];

        buildInputs = [
          pkgs.gtk3
          pkgs.webkitgtk_4_1
        ];

        postConfigure = ''
          rm -rf internal/webui/dist
          cp -r ${webDist} internal/webui/dist
        '';

        postInstall = ''
                    install -Dm644 internal/desktop/icon.png $out/share/icons/hicolor/256x256/apps/antigravity2api.png
                    mkdir -p $out/share/applications
                    cat << 'DESKTOP' > $out/share/applications/antigravity2api.desktop
          [Desktop Entry]
          Version=1.0
          Name=Antigravity2API
          Comment=Antigravity to OpenAI, Anthropic and Gemini compatible API
          Exec=antigravity2api
          Terminal=false
          Type=Application
          Icon=antigravity2api
          Categories=Network;Development;
          StartupWMClass=antigravity2api
          DESKTOP
        '';
      };

      antigravityFhs = pkgs.buildFHSEnv {
        name = "antigravity2api";
        targetPkgs = pkgs: [
          pkgs.cacert
          pkgs.gtk3
          pkgs.glib
          pkgs.pango
          pkgs.cairo
          pkgs.gdk-pixbuf
          pkgs.atk
          pkgs.at-spi2-atk
          pkgs.alsa-lib
          pkgs.libxkbcommon
          pkgs.libx11
          pkgs.libxcomposite
          pkgs.libxdamage
          pkgs.libxext
          pkgs.libxfixes
          pkgs.libxrandr
          pkgs.libxrender
          pkgs.libxtst
          pkgs.libxcb
          pkgs.libxt
          pkgs.nspr
          pkgs.nss
          pkgs.dbus
          pkgs.libglvnd
          pkgs.libgbm
          pkgs.mesa
          pkgs.ffmpeg
          pkgs.cups
          pkgs.libdrm
          pkgs.udev
          pkgs.fontconfig
          pkgs.freetype
          pkgs.zlib
          pkgs.libgpg-error
          pkgs.stdenv.cc.cc.lib
        ];
        runScript = "${antigravity2apiBin}/bin/antigravity2api";
      };

      antigravityAssets = pkgs.runCommand "antigravity2api-assets" { } ''
        mkdir -p $out/share
        cp -r ${antigravity2apiBin}/share/* $out/share/
      '';
    in
    (pkgs.symlinkJoin {
      name = "antigravity2api-${version}";
      paths = [
        antigravityFhs
        antigravityAssets
      ];
    })
    // {
      inherit (antigravityFhs) fhsenv;
    };

  sounduxPkg = pkgs.stdenv.mkDerivation {
    pname = "soundux";
    version = "0.2.8-unstable";

    src = pkgs.fetchgit {
      url = "https://github.com/Soundux/Soundux.git";
      rev = "e02845233221aff3261865afb7ea158d4a51bd52";
      fetchSubmodules = true;
      deepClone = false;
      hash = "sha256-Dc+6EqH/2TriT2zUYsF+Xe3O3+7DBTdbXqIEHu053Ik=";
    };

    nativeBuildInputs = [
      pkgs.cmake
      pkgs.pkg-config
      pkgs.wrapGAppsHook3
    ];

    buildInputs = [
      pkgs.pipewire
      pkgs.libpulseaudio
      pkgs.libx11
      pkgs.libxi
      pkgs.libxtst
      pkgs.libwnck
      pkgs.gtk3
      pkgs.webkitgtk_4_1
      pkgs.libappindicator-gtk3
      pkgs.tl-expected
      pkgs.openssl
      pkgs.glib
      pkgs.gst_all_1.gstreamer
      pkgs.gst_all_1.gst-plugins-base
      pkgs.gst_all_1.gst-plugins-good
    ];

    cmakeFlags = [ "-DCMAKE_POLICY_VERSION_MINIMUM=3.5" ];

    postPatch = ''
      substituteInPlace src/ui/impl/webview/lib/webviewpp/CMakeLists.txt \
        --replace-fail "webkit2gtk-4.0" "webkit2gtk-4.1"
      substituteInPlace CMakeLists.txt \
        --replace-fail 'set(CMAKE_INSTALL_PREFIX "/opt/soundux" CACHE PATH "Install path prefix, prepended onto install directories." FORCE)' "" \
        --replace-fail 'install(TARGETS soundux DESTINATION .)' 'install(TARGETS soundux DESTINATION bin)' \
        --replace-fail 'install(DIRECTORY "''${CMAKE_SOURCE_DIR}/build/dist" DESTINATION .)' 'install(DIRECTORY "''${CMAKE_SOURCE_DIR}/build/dist" DESTINATION bin)' \
        --replace-fail 'DESTINATION /usr/share/' 'DESTINATION share/'
      substituteInPlace lib/guardpp/CMakeLists.txt \
        --replace-fail 'include(FetchContent)' 'find_package(tl-expected REQUIRED)' \
        --replace-fail 'FetchContent_Declare(expected GIT_REPOSITORY "https://github.com/TartanLlama/expected")' "" \
        --replace-fail 'FetchContent_MakeAvailable(expected)' ""
      substituteInPlace deployment/soundux.desktop \
        --replace-fail "/opt/soundux/soundux" "soundux"
      substituteInPlace src/ui/impl/webview/webview.cpp \
        --replace-fail '"/usr/share/pixmaps/soundux.png"' "\"$out/share/pixmaps/soundux.png\""
      substituteInPlace src/helper/audio/linux/pipewire/forward.cpp \
        --replace-fail '"libpipewire-0.3.so.0"' '"${pkgs.pipewire}/lib/libpipewire-0.3.so.0"'
      substituteInPlace src/helper/audio/linux/pulseaudio/forward.cpp \
        --replace-fail '"libpulse.so.0"' '"${pkgs.libpulseaudio}/lib/libpulse.so.0"'
      substituteInPlace src/helper/icons/forward.cpp \
        --replace-fail '"libwnck-3.so.0"' '"${pkgs.libwnck}/lib/libwnck-3.so.0"'
      substituteInPlace src/helper/ytdl/youtube-dl.cpp \
        --replace-fail '"youtube-dl ' '"yt-dlp '
    '';

    preFixup = ''
      gappsWrapperArgs+=(
        --prefix PATH : ${
          pkgs.lib.makeBinPath (
            with pkgs;
            [
              ffmpeg
              yt-dlp
            ]
          )
        }
        --prefix LD_LIBRARY_PATH : ${
          pkgs.lib.makeLibraryPath (
            with pkgs;
            [
              pipewire
              libpulseaudio
              libwnck
            ]
          )
        }
      )
    '';
  };

  gtkshutdownPkg =
    (pkgs.callPackage (inputs.gtkshutdown + "/nix") {
      inputs = inputs.gtkshutdown.inputs;
      toolchain = pkgs.symlinkJoin {
        name = "rust-toolchain";
        paths = [
          pkgs.rustc
          pkgs.cargo
        ];
      };
    }).overrideAttrs
      (oldAttrs: {
        patches = (oldAttrs.patches or [ ]) ++ [
          ../../../stuff/patches/gtkshutdown.patch
        ];
      });

  json2xPkg = pkgs.callPackage "${inputs.nixpkgs}/pkgs/pkgs-lib/formats/json2x/package.nix" { };
  app2unitPkg = pkgs.app2unit.overrideAttrs (oldAttrs: {
    postPatch = (oldAttrs.postPatch or "") + ''
      echo "app2unit(1)" > app2unit.1.scd
    '';
  });

  pythonPkg = pkgs.python3.withPackages (
    ps: with ps; [
      tkinter
      debugpy
      pynvim
    ]
  );

  nhPkg = pkgs.nh.overrideAttrs (prev: {
    postPatch = (prev.postPatch or "") + ''
      rom_vendor="$(find "$cargoDepsCopy" -maxdepth 2 -type d -name 'rom-*' -print -quit)"
      test -n "$rom_vendor"
      rm -rf "$rom_vendor/src"
      cp -r "${inputs.rom}/rom/src" "$rom_vendor/src"
      chmod -R u+w "$rom_vendor/src"
    '';
  });

  romSandbox = pkgs.runCommand "rom-sandboxed" { } ''
    mkdir -p "$out/bin" "$out/libexec"
    cp -L "${inputs.rom.packages.${pkgs.stdenv.hostPlatform.system}.default}/bin/rom" "$out/libexec/rom"

    substitute "${pkgs.writeShellScript "rom-bwrap-runner" ''
      STATE_DIR="''${XDG_STATE_HOME:-$HOME/.local/state}/rom"
      CONFIG_DIR="''${XDG_CONFIG_HOME:-$HOME/.config}/rom"
      mkdir -p "$STATE_DIR" 2>/dev/null || true
      exec ${staticBwrap}/bin/bwrap \
        --unshare-all \
        --ro-bind /nix/store /nix/store \
        --dev /dev \
        --tmpfs /tmp \
        --bind "$STATE_DIR" "$STATE_DIR" \
        --ro-bind-try "$CONFIG_DIR" "$CONFIG_DIR" \
        --ro-bind-try /sys/fs/cgroup /sys/fs/cgroup \
        --chdir /tmp \
        @ROM_BIN@ "$@"
    ''}" "$out/bin/rom" \
      --replace-fail "@ROM_BIN@" "$out/libexec/rom"

    chmod +x "$out/bin/rom"
  '';

  nixSearchPkg = pkgs.nix-search;
  heliumPkg = inputs.helium.packages.${pkgs.stdenv.hostPlatform.system}.default.overrideAttrs {
    allowSubstitutes = false;
    preferLocalBuild = true;
  };

  translateZapretNixosPkg = pkgs.writeShellScriptBin "translate-zapret-nixos" (
    builtins.readFile ../../../stuff/home/packages/translate-zapret-nixos.sh
  );

  qt6ctPkg = pkgs.kdePackages.qt6ct.overrideAttrs (prev: {
    patches = prev.patches or [ ] ++ [ ../../../stuff/patches/qt6ct-shenanigans.patch ];
    buildInputs = prev.buildInputs or [ ] ++ [
      pkgs.kdePackages.kconfig
      pkgs.kdePackages.kcolorscheme
      pkgs.kdePackages.kiconthemes
      pkgs.kdePackages.qqc2-desktop-style
    ];
  });

  aria2Pkg = pkgs.aria2.overrideAttrs (prev: {
    patches = prev.patches or [ ] ++ [ ../../../stuff/patches/max-connection-to-unlimited.patch ];
  });

  anicliRuPkg =
    let
      workspace = inputs.uv2nix.lib.workspace.loadWorkspace {
        workspaceRoot = inputs.anicli-ru;
      };
      overlay = workspace.mkPyprojectOverlay {
        sourcePreference = "wheel";
      };
      pythonSet =
        (pkgs.callPackage inputs.pyproject-nix.build.packages { python = pkgs.python312; }).overrideScope
          (
            lib.composeManyExtensions [
              inputs.pyproject-build-systems.overlays.default
              overlay
            ]
          );
      anicliPkg = pythonSet.anicli-ru;
      venv = pythonSet.mkVirtualEnv "anicli-ru-env" (
        workspace.deps.default // { anicli-ru = [ "all" ]; }
      );
    in
    pkgs.runCommand "anicli-ru-${anicliPkg.version or "latest"}"
      {
        nativeBuildInputs = [ pkgs.makeWrapper ];
      }
      ''
        mkdir -p $out/bin
        makeWrapper ${venv}/bin/anicli-ru $out/bin/anicli-ru \
          --prefix PATH : ${lib.makeBinPath [ pkgs.mpv ]}
      '';

  diskoPkg = inputs.disko.packages.${pkgs.stdenv.hostPlatform.system}.default.override {
    path = inputs.nixpkgs;
  };

  ventoyFullGtkPkg = pkgs.ventoy-full-gtk.overrideAttrs (
    _: prevAttrs: {
      postInstall = (prevAttrs.postInstall or "") + ''
        GUI_BIN="$(echo "$out"/share/ventoy/tool/*/Ventoy2Disk.gtk3)"
        cat << EOF > "$out/bin/ventoy-gui"
        #!${pkgs.bash}/bin/bash
        set -euo pipefail
        VENTOY_PATH="$out/share/ventoy"
        GUI_BIN="$GUI_BIN"
        if [ "\''${EUID}" -ne 0 ]; then
          exec pkexec env \
            PATH="\$PATH" \
            XDG_DATA_HOME="\$XDG_DATA_HOME" \
            WAYLAND_DISPLAY="\$XDG_RUNTIME_DIR/\$WAYLAND_DISPLAY" \
            DISPLAY="\$DISPLAY" \
            GTK_THEME="\$GTK_THEME" \
            "\$0" "\$@"
        fi
        cd "\$VENTOY_PATH"
        exec "\$GUI_BIN" "\$@"
        EOF
        chmod +x "$out/bin/ventoy-gui"
        wrapProgram "$out/bin/ventoy-gui" \
          --prefix PATH : "${pkgs.lib.makeBinPath prevAttrs.buildInputs}"
      '';
    }
  );

  aero-control-center = pkgs.stdenv.mkDerivation {
    pname = "aero-control-center";
    version = "0.1.0";
    src = inputs.aero-control-center;

    nativeBuildInputs = with pkgs; [
      cmake
      pkg-config
      qt6.wrapQtAppsHook
    ];

    buildInputs = with pkgs; [
      qt6.qtbase
      libusb1
    ];

    postInstall = ''
      if [ ! -d $out/bin ]; then
        mkdir -p $out/bin
        mv $out/AeroControlCenter $out/bin/ || true
      fi
      mkdir -p $out/lib/udev/rules.d
      if [ -f ../70-keyboard.rules ]; then
        cp ../70-keyboard.rules $out/lib/udev/rules.d/70-keyboard.rules
      fi
    '';
  };

  valentPkg = pkgs.valent.overrideAttrs (oldAttrs: {
    buildInputs = (oldAttrs.buildInputs or [ ]) ++ [ pkgs.wayland ];
    patches = (oldAttrs.patches or [ ]) ++ [
      ../../../stuff/patches/valent-wayland-clipboard.patch
    ];
  });

  run0editPkg = pkgs.stdenv.mkDerivation rec {
    pname = "run0edit";
    version = "0.7.2";
    src = inputs.run0edit;

    patches = [
      ../../../stuff/patches/run0edit.patch
    ];

    nativeBuildInputs = [ pkgs.python3 ];
    buildInputs = [ pkgs.python3 ];

    postPatch = ''
      substituteInPlace run0edit_main.py \
        --replace-fail '@VERSION@' '${version}' \
        --replace-fail '@LIBEXECDIR@' "$out/libexec" \
        --replace-fail '@SYSCONFDIR@' "/etc"
    '';

    installPhase = ''
      mkdir -p $out/bin $out/libexec/run0edit $out/share/run0edit
      install -m 0755 run0edit_main.py $out/bin/run0edit
      install -m 0644 run0edit_inner.py $out/libexec/run0edit/run0edit_inner.py
      install -m 0644 data/editor.conf $out/share/run0edit/editor.conf
      patchShebangs $out/bin/run0edit $out/libexec/run0edit/run0edit_inner.py
    '';
  };

  myHomePackages = [
    pkgs.xwayland-satellite
    pkgs.sushi
    pkgs.mokutil
    pkgs.clang
    pkgs.gnutar
    pkgs.procps
    pkgs.seahorse
    pkgs.vista-fonts
    pkgs.corefonts
    pkgs.noto-fonts
    pkgs.noto-fonts-monochrome-emoji
    pkgs.liberation_ttf
    pkgs.nerd-fonts.jetbrains-mono
    pkgs.usbguard-notifier
    pkgs.dnsutils
    pkgs.nmap
    pkgs.podman-compose
    pkgs.cmatrix
    pkgs.dpkg
    pkgs.libinput
    pkgs.nftables
    pkgs.wev
    pkgs.binwalk
    pkgs.iperf3
    pkgs.wireshark
    pkgs.gh
    pkgs.git-repo
    pkgs.gpu-screen-recorder-gtk
    pkgs.qdiskinfo
    pkgs.blender
    pkgs.krita
    pkgs.mindustry
    pkgs.dash
    pkgs.openrgb-with-all-plugins
    pkgs.stress-ng
    pkgs.furmark
    pkgs.xrdb
    pkgs.nix-tree
    pkgs.n-m3u8dl-re
    pkgs.yt-dlp
    pkgs.pi-coding-agent
    pkgs.gcc
    pkgs.libcap-text-verifier
    pkgs.curl
    pkgs.libxkbcommon
    pkgs.sbsigntool
    pkgs.slurp
    pkgs.w3m-nographics
    pkgs.testdisk
    pkgs.ms-sys
    pkgs.efivar
    pkgs.parted
    pkgs.gptfdisk
    pkgs.ccrypt
    pkgs.cryptsetup
    pkgs.fuse
    pkgs.fuse3
    pkgs.sshfs-fuse
    pkgs.screen
    pkgs.tcpdump
    pkgs.sdparm
    pkgs.hdparm
    pkgs.pciutils
    pkgs.innoextract
    pkgs.btrfs-progs
    pkgs.unzip
    pkgs.dosfstools
    pkgs.gum
    pkgs.tpm2-tools
    pkgs.uefi-firmware-parser
    pkgs.uefitool
    pkgs.flashrom
    pkgs.acpica-tools
    pkgs.lolcat
    pkgs.openssl
    pkgs.gparted
    pkgs.neovim-remote
    pkgs.stylua
    pkgs.rustup
    pkgs.vscode-extensions.ms-vscode.cpptools
    pkgs.hexpatch
    pkgs.tinyxxd
    pkgs.bash-language-server
    pkgs.vscode-langservers-extracted
    pkgs.jdt-language-server
    pkgs.lua-language-server
    pkgs.taplo
    pkgs.yaml-language-server
    pkgs.shellcheck
    pkgs.shfmt
    pkgs.tmux
    pkgs.tree-sitter
    pkgs.ripgrep
    pkgs.ruff
    pkgs.basedpyright
    pkgs.cmake-lint
    pkgs.clang-tools
    pkgs.cmake-language-server
    pkgs.duperemove
    pkgs.psmisc
    pkgs.woeusb-ng
    pkgs.wimlib
    pkgs.lsof
    pkgs.ddrescue
    pkgs.smartmontools
    pkgs.uv
    pkgs.bindfs
    pkgs.imagemagick
    pkgs.sbctl
    pkgs.virt-manager
    pkgs.jq
    pkgs.wayvr
    pkgs.xhost
    pkgs.dante
    pkgs.patchelf
    pkgs.file
    pkgs.gnome-boxes
    pkgs.lsd
    pkgs.e2fsprogs
    pkgs.efitools
    pkgs.efibootmgr
    pkgs.kdiskmark
    pkgs.nixfmt
    pkgs.sshfs
    pkgs.gdu
    pkgs.nixd
    pkgs.go
    pkgs.gopls
    pkgs.delve
    pkgs.gotools
    pkgs.wget
    pkgs.zenity
    pkgs.linuxConsoleTools
    pkgs.evtest
    pkgs.bat
    pkgs.nvme-cli
    pkgs.ethtool
    pkgs.killall
    pkgs.unrar
    pkgs.zip
    pkgs.dmidecode
    pkgs.usbutils
    pkgs.adwaita-icon-theme
    pkgs.vmpk
    pkgs.socat
    pkgs.neovide
    pkgs._7zz-rar
    pkgs.crudini
    pkgs.lndir
    pkgs.texinfoInteractive
    pkgs.xkbcomp
    pkgs.nvtop
    pkgs.xkeyboard-config
    pkgs.scanmem
    pkgs.comma
    pkgs.remmina
    pkgs.mangohud
    pkgs.jdk25
    pkgs.moonlight-qt
    pkgs.osu-lazer-bin
    pkgs.xonotic
    pkgs.supertux
    pkgs.supertuxkart
    pkgs.pavucontrol
    pkgs.qalculate-gtk
    pkgs.distrobox
    pkgs.qbittorrent
    pkgs.gdb
    pkgs.wiggle
    pkgs.nodejs
    pkgs.libreoffice
    pkgs.protonplus
    pkgs.gimp3-with-plugins
    pkgs.gamescope
    pkgs.android-tools
    pkgs.compsize
    pkgs.erofs-utils
    pkgs.gsettings-desktop-schemas
    pkgs.resources
    pkgs.quickshell
    pkgs.hunspell
    pkgs.hunspellDicts.en_US-large
    pkgs.hunspellDicts.ru_RU
    pkgs.libsForQt5.qt5ct
    pkgs.libsForQt5.qtstyleplugin-kvantum
    pkgs.kdePackages.qtstyleplugin-kvantum
    pkgs.kdePackages.qtdeclarative
    pkgs.kdePackages.kdenlive
    pkgs.yad
    pkgs.rsync
    pkgs.strace
    pkgs.nix-diff
    pkgs.migrate-to-uv
    pkgs.ssdeep
    pkgs.kdePackages.kservice
    pkgs.libsForQt5.qtsvg
    pkgs.kdePackages.qtsvg
    pkgs.kdePackages.dolphin
    pkgs.kdePackages.ark
    pkgs.pulseaudio
    pkgs.nautilus
    pkgs.file-roller
    pkgs.libnotify
    pkgs.brightnessctl
    pkgs.qimgv
    pkgs.myxer
    pkgs.ffmpeg-full
    pkgs.ffmpegthumbnailer
    pkgs.hyprpicker
    pkgs.wttrbar
    pkgs.makeWrapper
    pkgs.makeBinaryWrapper
    pkgs.dieHook
    pkgs.shellcheck.doc
    pkgs.python3Packages.xmltodict

    valentPkg
    aero-control-center
    json2xPkg
    diskoPkg
    ventoyFullGtkPkg
    translateZapretNixosPkg
    nhPkg
    app2unitPkg
    run0editPkg
    pythonPkg
    nixSearchPkg
    heliumPkg
    qt6ctPkg
    aria2Pkg
    gtkshutdownPkg
    anicliRuPkg

    toneLibGFXSandbox
    aistudio2apiSandbox
    geminiWeb2ApiSandbox
    antigravity2apiSandbox
    romSandbox
    sounduxSandbox
    prismLauncherSandbox
    discordSandbox
    ayugramDesktopSandbox
    enteAuthSandbox
  ];

  collectPairedPackages =
    pkg:
    if pkg ? passthru.pairedPackages then
      pkg.passthru.pairedPackages
    else
      lib.unique ([ pkg ] ++ (map (outName: pkg.${outName} or pkg) (pkg.outputs or [ ])));

  processMergedPackage =
    entry:
    let
      winner = builtins.elemAt entry 0;
      loser = builtins.elemAt entry 1;
      name1 = winner.pname or (lib.getName winner);
      name2 = loser.pname or (lib.getName loser);
      name =
        if builtins.length entry > 2 && builtins.elemAt entry 2 != null then
          builtins.elemAt entry 2
        else
          "${name1}-${name2}-merged";
      prio =
        if builtins.length entry > 3 && builtins.elemAt entry 3 != null then
          builtins.elemAt entry 3
        else
          lib.meta.defaultPriority;
      pairedPackages = lib.unique (collectPairedPackages winner ++ collectPairedPackages loser);
      merged = pkgs.buildEnv {
        inherit name;
        paths = [
          (lib.hiPrio winner)
          (lib.lowPrio loser)
        ];
        extraOutputsToInstall = config.home.extraOutputsToInstall;
      };
    in
    (lib.setPrio prio merged)
    // {
      passthru = (merged.passthru or { }) // {
        inherit pairedPackages;
      };
    };

  xdgUtilsPatched = pkgs.xdg-utils.overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [
      ../../../stuff/patches/xdg-utils-open-app2unit.patch
    ];
    passthru = old.passthru // {
      solutions = map (
        sol:
        if sol.scripts == [ "bin/xdg-open" ] then
          sol
          // {
            fake = sol.fake // {
              external = sol.fake.external ++ [
                "app2unit-wrapped"
                "xdg-terminal-exec"
              ];
            };
          }
        else
          sol
      ) old.passthru.solutions;
    };
  });

  mergedPackages = [
    [
      xdgUtilsPatched
      pkgs.xdg-utils
      "xdg-utils-merged"
    ]
    [
      pkgs.kdePackages.qtsvg
      pkgs.libsForQt5.qtsvg
    ]
    [
      pkgs.openssl
      pkgs.libressl
    ]
    [
      pkgs.clang
      pkgs.gcc
    ]
    [
      pkgs.dconf
      osConfig.services.gvfs.package
    ]
    [
      pkgs.tinyxxd
      pkgs.neovim
    ]
    [
      pkgs.gnutar
      pkgs.cpio
    ]
    [
      osConfig.scripts."pkexec.rs"
      pkgs.polkit
    ]
    [
      osConfig.scripts."run0.rs"
      (processMergedPackage [
        pkgs.systemd
        pkgs.openresolv
      ])
    ]
    [
      pkgs.procps
      (processMergedPackage [
        (processMergedPackage [
          pkgs.shadow
          pkgs.util-linux
        ])
        pkgs.coreutils-full
      ])
      "core-unix-tools-merged"
    ]
  ];

  mergedPairs = map processMergedPackage mergedPackages;

  allPairedPackages = lib.unique (lib.concatMap (m: m.passthru.pairedPackages) mergedPairs);

  isPaired =
    p:
    let
      pName = p.pname or (lib.getName p);
    in
    lib.any (
      paired:
      let
        pairedName = paired.pname or (lib.getName paired);
      in
      p == paired
      || (p ? outPath && paired ? outPath && p.outPath == paired.outPath)
      || pName == pairedName
    ) allPairedPackages;

  allHomePackages = lib.unique (
    (lib.filter (p: !isPaired p) myHomePackages)
    ++ (lib.filter (p: !isPaired p) (osConfig.environment.systemPackages or [ ]))
    ++ steamExtraPackages
    ++ mergedPairs
    ++ [
      steamSandbox
      steamSandbox.run
    ]
  );

  strictHomeEnv = pkgs.buildEnv {
    name = "strict-home-env";
    paths = map (lib.setPrio lib.meta.defaultPriority) allHomePackages;
    inherit (config.home) extraOutputsToInstall;
    ignoreCollisions = false;
    checkCollisionContents = true;
  };

in
{
  home.extraOutputsToInstall = osConfig.environment.extraOutputsToInstall ++ [
    "lib"
    "out"
    "bin"
    "jack"
    "dev"
  ];

  home.packages = allHomePackages;

  rust-helpers.settings.bins.xdg_open = "${xdgUtilsPatched}/bin/xdg-open";

  home.sessionVariables.NIX_LD_LIBRARY_PATH = "${strictHomeEnv}/lib";

  systemd.user.services.valent = {
    Install.WantedBy = [ "graphical-session.target" ];

    Unit = {
      Description = "Valent KDE Connect Service";
      PartOf = [ "graphical-session.target" ];
      Requires = [ "ssh-agent.service" ];
      After = [
        "graphical-session.target"
        "ssh-agent.service"
      ];
    };

    Service = {
      Type = "dbus";
      BusName = "ca.andyholmes.Valent";
      ExecStart = "${valentPkg}/bin/valent --gapplication-service";
      Environment = "SSH_AUTH_SOCK=%t/ssh-agent";
      Restart = "on-failure";
      RestartSec = 3;

      # Uses xdg-desktop-portal -> stays in host userns (no mount/UTS/net ns)
      NoNewPrivileges = true;
      LockPersonality = true;
      RestrictNamespaces = true;
      RestrictRealtime = true;
      RestrictSUIDSGID = true;
      KeyringMode = "private";
      RestrictAddressFamilies = [
        "AF_UNIX"
        "AF_INET"
        "AF_INET6"
        "AF_NETLINK"
        "AF_BLUETOOTH"
      ];
      SystemCallArchitectures = "native";
      SystemCallErrorNumber = "EPERM";
      SystemCallFilter = [
        "@system-service"
        "~@mount"
        "~@module"
        "~@raw-io"
        "~@reboot"
        "~@swap"
        "~@clock"
        "~@debug"
        "~@obsolete"
        "~@cpu-emulation"
      ];
    };
  };
}
