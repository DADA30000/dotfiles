{
  config,
  osConfig,
  pkgs,
  inputs,
  lib,
  ...
}:
let
  cfg = config.hyprland;
  oo7PortalPatched = pkgs.oo7-portal.overrideAttrs (prev: {
    postPatch = (prev.postPatch or "") + ''
      substituteInPlace "$cargoDepsCopy"/source-registry-0/ashpd-*/src/desktop/secret.rs \
        --replace-fail \
          '#[serde(with = "optional", skip_serializing_if = "Option::is_none")]
          token: Option<String>,' \
          '#[serde(default, with = "optional", skip_serializing_if = "Option::is_none")]
          token: Option<String>,'
    '';
  });
  hyprlandPreviewSharePickerPkg = pkgs.hyprland-preview-share-picker.overrideAttrs (prev: {
    patches = (prev.patches or [ ]) ++ [ ../../../stuff/patches/hyprland-preview-share-picker.patch ];
    nativeBuildInputs = (prev.nativeBuildInputs or [ ]) ++ [
      pkgs.wayland-protocols
      pkgs.hyprland-protocols
    ];
    buildInputs = (prev.buildInputs or [ ]) ++ [
      pkgs.libgbm
      pkgs.wayland-protocols
      pkgs.hyprland-protocols
    ];
  });
  nautilus-extensions = pkgs.callPackage ./nautilus-extensions.nix { };
  mkPluginPermissionEntries = list: map mkPluginPermissionEntry list;
  mkPluginExecEntries = list: lib.concatLines (map mkPluginExecEntry list);
  mkPluginExecEntry = plugin: "hl.exec_cmd [[${plugin-loader plugin}/bin/hypr-plugin-loader]]";
  mkPluginPermissionEntry = plugin: {
    binary = "${lib.escapeRegex "${plugin-loader plugin}/bin/hypr-plugin-loader"}";
    type = "plugin";
    mode = "allow";
  };
  hypr-session-lock-blur = pkgs.stdenv.mkDerivation {
    pname = "hypr-session-lock-blur";
    version = "0.1.0";
    nativeBuildInputs = [ pkgs.pkg-config ];
    dontUnpack = true;
    buildInputs = [
      config.wayland.windowManager.hyprland.finalPackage
    ]
    ++ config.wayland.windowManager.hyprland.finalPackage.buildInputs;
    buildPhase = ''
      export PKG_CONFIG_PATH="${config.wayland.windowManager.hyprland.finalPackage.dev}/share/pkgconfig:$PKG_CONFIG_PATH"
      $CXX -shared -fPIC --no-gnu-unique -std=c++23 \
        $(pkg-config --cflags hyprland) \
        ${../../../stuff/home/hyprland/hypr-session-lock-blur.cpp} -o libhypr-session-lock-blur.so
    '';
    installPhase = ''
      mkdir -p $out/lib
      cp libhypr-session-lock-blur.so $out/lib/
    '';
  };
  plugins = [ hypr-session-lock-blur ];

  plugin-loader =
    pkg:
    let
      pluginPath = if lib.types.package.check pkg then "${pkg}/lib/lib${pkg.pname}.so" else pkg;
    in
    pkgs.stdenv.mkDerivation {
      pname = "${pkg.pname}-loader";
      version = "1.0";
      dontUnpack = true;

      buildPhase = ''
        $CC -O3 -flto -pipe -fPIE -pie -Wl,-s \
          -DPLUGIN_PATH="\"${pluginPath}\"" \
          ${../../../stuff/home/hyprland/hypr-plugin-loader.c} -o hypr-plugin-loader
      '';

      installPhase = ''
        mkdir -p $out/bin
        cp hypr-plugin-loader $out/bin/
      '';
    };
in
{
  options.hyprland = {
    enable = lib.mkEnableOption "my Hyprland configuration";
    enable-plugins = lib.mkEnableOption "Hyprland plugins";
    additional-monitors = lib.mkOption {
      default = [ ];
      type = lib.types.listOf lib.types.attrs;
    };
  };

  config = lib.mkIf cfg.enable {
    home = {
      sessionVariables.NAUTILUS_4_EXTENSION_DIR = "${pkgs.nautilus-python}/lib/nautilus/extensions-4";
      packages = [
        pkgs.oo7
        hyprlandPreviewSharePickerPkg
      ];
    };
    wayland.windowManager.hyprland = {
      enable = true;
      package = pkgs.hyprland.override { enableXWayland = false; };
      systemd.enable = false;
      xwayland.enable = false;
      configType = "lua";
      xdph.settings.screencopy.custom_picker_binary = "hyprland-preview-share-picker";
      extraLuaFiles."00-init" = {
        autoLoad = true;
        content = ''
          smw = require('plugins.split-monitor-workspaces')
          smw.setup({ enable_persistent_workspaces = false })
        '';
      };
      submaps.passthrough.settings.bind = [
        {
          _args = [
            "escape"
            (lib.generators.mkLuaInline "hl.dsp.submap('reset')")
          ];
        }
      ];
      settings =
        let
          mod = "SUPER";
          mkBind =
            transform:
            map (pair: {
              _args = [
                (builtins.elemAt pair 0)
                (lib.generators.mkLuaInline (transform (builtins.elemAt pair 1)))
              ]
              ++ (lib.lists.drop 2 pair);
            });

          bind = mkBind (cmd: cmd);
          bind-exec = mkBind (cmd: "hl.dsp.exec_raw [[${cmd}]]");
        in
        {
          monitor = [
            {
              output = "";
              mode = "highres";
              position = "auto";
              scale = "auto";
            }
          ]
          ++ cfg.additional-monitors;
          curve = [
            {
              _args = [
                "easeIn"
                {
                  type = "bezier";
                  points = [
                    [
                      0.38
                      0.04
                    ]
                    [
                      1
                      0.075
                    ]
                  ];
                }
              ];
            }
            {
              _args = [
                "fade"
                {
                  type = "bezier";
                  points = [
                    [
                      0.165
                      0.84
                    ]
                    [
                      0.44
                      1
                    ]
                  ];
                }
              ];
            }
            {
              _args = [
                "woosh"
                {
                  type = "bezier";
                  points = [
                    [
                      0.445
                      0.05
                    ]
                    [
                      0
                      1
                    ]
                  ];
                }
              ];
            }
          ];
          gesture = [
            {
              fingers = 3;
              direction = "horizontal";
              action = "workspace";
            }
            {
              fingers = 3;
              direction = "pinch";
              action = "cursor_zoom";
              mode = "live";
            }
          ];
          animation = [
            {
              leaf = "fadePopups";
              enabled = false;
            }
            {
              leaf = "windowsMove";
              enabled = true;
              speed = 5;
              bezier = "default";
            }
            {
              leaf = "windowsIn";
              enabled = true;
              speed = 2;
              bezier = "fade";
              style = "popin 90%";
            }
            {
              leaf = "windows";
              enabled = true;
              speed = 7;
              bezier = "default";
              style = "slide";
            }
            {
              leaf = "windowsOut";
              enabled = true;
              speed = 3;
              bezier = "fade";
              style = "popin 90%";
            }
            {
              leaf = "fadeSwitch";
              enabled = true;
              speed = 7;
              bezier = "default";
            }
            {
              leaf = "fadeOut";
              enabled = true;
              speed = 3;
              bezier = "fade";
            }
            {
              leaf = "fadeLayers";
              enabled = true;
              speed = 3;
              bezier = "fade";
            }
            {
              leaf = "fadeLayersOut";
              enabled = true;
              speed = 2;
              bezier = "easeIn";
            }
            {
              leaf = "workspaces";
              enabled = true;
              speed = 4;
              bezier = "woosh";
              style = "slide";
            }
            {
              leaf = "layers";
              enabled = true;
              speed = 3;
              bezier = "fade";
              style = "popin 90%";
            }
            {
              leaf = "layersOut";
              enabled = true;
              speed = 2;
              bezier = "easeIn";
              style = "popin 90%";
            }
          ];
          config = {
            xwayland = {
              enabled = false;
              force_zero_scaling = true;
            };
            input = {
              kb_layout = "us,ru";
              kb_options = "grp:alt_shift_toggle";
              repeat_delay = 150;
              repeat_rate = 35;
              follow_mouse = 1;
              mouse_refocus = true;
              float_switch_override_focus = 1;
              touchpad = {
                natural_scroll = true;
                scroll_factor = 0.5;
                clickfinger_behavior = true;
                tap_to_click = true;
                disable_while_typing = false;
              };
              touchdevice.enabled = true;
              sensitivity = 1;
              accel_profile = "flat";
            };
            gestures = {
              workspace_swipe_distance = 1000;
              workspace_swipe_invert = true;
              workspace_swipe_cancel_ratio = 0.1;
              workspace_swipe_forever = true;
              workspace_swipe_create_new = true;
              workspace_swipe_direction_lock = false;
            };
            general = {
              gaps_in = 5;
              gaps_out = 5;
              border_size = 0;
              layout = "dwindle";
              allow_tearing = false;
            };
            debug.full_cm_proto = true;
            ecosystem = {
              no_update_news = true;
              enforce_permissions = true;
            };
            cursor = {
              no_warps = false;
              no_hardware_cursors = false;
              zoom_disable_aa = true;
            };
            decoration = {
              rounding = 10;
              blur = {
                enabled = true;
                popups = true;
                popups_ignorealpha = 0;
                ignore_opacity = true;
                size = 10;
                brightness = 0.8;
                passes = 4;
                noise = 0;
                vibrancy = 0;
              };
            };
            animations = {
              enabled = true;
              workspace_wraparound = false;
            };
            debug = {
              enable_stdout_logs = false;
              disable_logs = true;
            };
            dwindle.preserve_split = true;
            misc = {
              vrr = 0;
              enable_anr_dialog = false;
              disable_watchdog_warning = true;
              disable_hyprland_logo = true;
              background_color = "0x000000";
              enable_swallow = false;
              animate_manual_resizes = false;
              animate_mouse_windowdragging = false;
              swallow_regex = "^(kitty|lutris|bottles|alacritty)$";
              swallow_exception_regex = "^(ncspot)$";
              force_default_wallpaper = 2;
              session_lock_xray = true;
              session_lock_blur = true;
            };
            binds.scroll_event_delay = 0;
          };
          bind =
            bind-exec [
              [
                "ALT + TAB"
                "noctalia msg window-switcher"
              ]
              [
                "${mod} + M"
                "noctalia msg panel-toggle session"
              ]
              [
                "code:121"
                "noctalia msg volume-mute"
              ]
              [
                "Print"
                "noctalia msg screenshot-region"
              ]
              [
                "CTRL + Print"
                "noctalia msg screenshot-annotate"
              ]
              [
                "SHIFT + Print"
                "noctalia msg screenshot-fullscreen"
              ]
              [
                "${mod} + B"
                "app2unit -- uuctl"
              ]
              [
                "${mod} + CTRL + R"
                "app2unit -- save-replay"
              ]
              [
                "${mod} + CTRL + U"
                "app2unit -- update-damn-nixos"
              ]
              [
                "${mod} + CTRL + V"
                "noctalia msg panel-toggle clipboard"
              ]
              [
                "${mod} + H"
                "noctalia msg bar-toggle"
              ]
              [
                "${mod} + L"
                "noctalia msg session lock"
              ]
              [
                "${mod} + CTRL + C"
                "hypr-kill-cgroup"
              ]
              [
                "${mod} + SHIFT + CTRL + C"
                "hyprctl kill"
              ]
              [
                "code:232"
                "noctalia msg brightness-down"
                { repeating = true; }
              ]
              [
                "code:233"
                "noctalia msg brightness-up"
                { repeating = true; }
              ]
              [
                "code:122"
                "noctalia msg volume-down"
                { repeating = true; }
              ]
              [
                "code:123"
                "noctalia msg volume-up"
                { repeating = true; }
              ]
              [
                "${mod} + CTRL + ${mod}_L "
                "noctalia-run"
                { release = true; }
              ]
              [
                "${mod} + ${mod}_L"
                "noctalia msg panel-toggle launcher"
                { release = true; }
              ]
              [
                "${mod} + CTRL + Q"
                "app2unit -- kitty"
              ]
              [
                "${mod} + F2"
                "app2unit -- sheesh.sh"
              ]
              [
                "${mod} + Q"
                "app2unit -- xdg-terminal-exec"
              ]
              [
                "${mod} + Z"
                "app2unit -- zen-twilight"
              ]
              [
                "${mod} + E"
                "app2unit -- nautilus -w"
              ]
            ]
            ++ bind [
              [
                "${mod} + ALT + mouse_up"
                "function() hl.config({ cursor = { zoom_factor = (hl.get_config('cursor:zoom_factor') or 1) + 1 } }) end"
              ]
              [
                "${mod} + ALT + mouse_down"
                "function() hl.config({ cursor = { zoom_factor = math.max(1, (hl.get_config('cursor:zoom_factor') or 1) - 1) } }) end"
              ]
              [
                "${mod} + CTRL + mouse_up"
                "function() hl.config({ cursor = { zoom_factor = (hl.get_config('cursor:zoom_factor') or 1) + 100 } }) end"
              ]
              [
                "${mod} + CTRL + mouse_down"
                "function() hl.config({ cursor = { zoom_factor = math.max(1, (hl.get_config('cursor:zoom_factor') or 1) - 100) } }) end"
              ]
              [
                "ALT + R"
                "hl.dsp.submap 'passthrough'"
              ]
              [
                "${mod} + C"
                "hl.dsp.window.close()"
              ]
              [
                "${mod} + CTRL + F"
                "hl.dsp.window.fullscreen_state {internal = 0, client = 3}"
              ]
              [
                "${mod} + V"
                "hl.dsp.window.float()"
              ]
              [
                "${mod} + P"
                "hl.dsp.window.pseudo()"
              ]
              [
                "${mod} + J"
                "hl.dsp.layout 'togglesplit'"
              ]
              [
                "${mod} + F"
                "hl.dsp.window.fullscreen()"
              ]
              [
                "${mod} + left"
                "hl.dsp.focus { direction = 'l' }"
              ]
              [
                "${mod} + right"
                "hl.dsp.focus { direction = 'r' }"
              ]
              [
                "${mod} + up"
                "hl.dsp.focus { direction = 'u' }"
              ]
              [
                "${mod} + down"
                "hl.dsp.focus { direction = 'd' }"
              ]
              [
                "${mod} + 1"
                "smw.workspace('1')"
              ]
              [
                "${mod} + 2"
                "smw.workspace('2')"
              ]
              [
                "${mod} + 3"
                "smw.workspace('3')"
              ]
              [
                "${mod} + 4"
                "smw.workspace('4')"
              ]
              [
                "${mod} + 5"
                "smw.workspace('5')"
              ]
              [
                "${mod} + 6"
                "smw.workspace('6')"
              ]
              [
                "${mod} + 7"
                "smw.workspace('7')"
              ]
              [
                "${mod} + 8"
                "smw.workspace('8')"
              ]
              [
                "${mod} + 9"
                "smw.workspace('9')"
              ]
              [
                "${mod} + 0"
                "smw.workspace('10')"
              ]
              [
                "${mod} + SHIFT + 1"
                "smw.move_to_workspace('1')"
              ]
              [
                "${mod} + SHIFT + 2"
                "smw.move_to_workspace('2')"
              ]
              [
                "${mod} + SHIFT + 3"
                "smw.move_to_workspace('3')"
              ]
              [
                "${mod} + SHIFT + 4"
                "smw.move_to_workspace('4')"
              ]
              [
                "${mod} + SHIFT + 5"
                "smw.move_to_workspace('5')"
              ]
              [
                "${mod} + SHIFT + 6"
                "smw.move_to_workspace('6')"
              ]
              [
                "${mod} + SHIFT + 7"
                "smw.move_to_workspace('7')"
              ]
              [
                "${mod} + SHIFT + 8"
                "smw.move_to_workspace('8')"
              ]
              [
                "${mod} + SHIFT + 9"
                "smw.move_to_workspace('9')"
              ]
              [
                "${mod} + SHIFT + 0"
                "smw.move_to_workspace('10')"
              ]
              [
                "${mod} + S"
                "hl.dsp.workspace.toggle_special 'magic'"
              ]
              [
                "${mod} + SHIFT + S"
                "smw.move_to_workspace 'special:magic'"
              ]
              [
                "${mod} + mouse_up"
                "smw.workspace 'e+1'"
              ]
              [
                "${mod} + mouse_down"
                "smw.workspace 'e-1'"
              ]
              [
                "${mod} + mouse:272"
                "hl.dsp.window.drag()"
                { mouse = true; }
              ]
              [
                "${mod} + mouse:273"
                "hl.dsp.window.resize()"
                { mouse = true; }
              ]
            ];
          window_rule = [
            {
              float = true;
              match.class = "ch.wysbd.hyprland-preview-share-picker";
            }
            {
              float = true;
              match.title = "Извлечённый текст";
            }
            {
              float = true;
              match = {
                class = "steam";
                title = "negative:Steam";
              };
            }
          ];
          permission = [
            {
              binary = lib.escapeRegex "${pkgs.sunshine}/bin/.sunshine-wrapped";
              type = "screencopy";
              mode = "allow";
            }
            {
              binary = lib.escapeRegex "${config.programs.noctalia.package}/bin/.noctalia-wrapped";
              type = "screencopy";
              mode = "allow";
            }
            {
              binary = lib.escapeRegex "${config.programs.noctalia.package}/bin/.noctalia-wrapped";
              type = "cursorpos";
              mode = "allow";
            }
            {
              binary = lib.escapeRegex "${hyprlandPreviewSharePickerPkg}/bin/hyprland-preview-share-picker";
              type = "screencopy";
              mode = "allow";
            }
            {
              binary = lib.escapeRegex "${config.wayland.windowManager.hyprland.finalPortalPackage}/libexec/.xdg-desktop-portal-hyprland-wrapped";
              type = "screencopy";
              mode = "allow";
            }
          ]
          ++ mkPluginPermissionEntries plugins;
          layer_rule = [
            {
              blur = true;
              blur_popups = true;
              match.namespace = ".*";
            }
            {
              no_anim = true;
              ignore_alpha = 0;
              match.namespace = "^noctalia-.*$";
            }
            {
              no_anim = true;
              blur = false;
              match.namespace = "selection";
            }
          ];
          on = [
            {
              _args = [
                "hyprland.start"
                (lib.generators.mkLuaInline ''
                  function () 
                    ${mkPluginExecEntries plugins}
                    hl.exec_cmd [[app2unit -s b -- kbuildsycoca6]]
                    hl.exec_cmd [[app2unit -s b -- fumon]]
                    hl.exec_cmd [[app2unit -s b -- xhost +si:localuser:root]]
                    hl.exec_cmd [[app2unit -s b -- dash -c 'echo "Xft.dpi: 96" | xrdb -merge']]
                  end
                '')
              ];
            }
          ];
        };
    };
    xdg = {
      dataFile.nautilus-python.source = "${nautilus-extensions}/share/nautilus-python";
      configFile = {
        "hypr/plugins/split-monitor-workspaces".source = inputs.split-monitor-workspaces;
        "hyprland-preview-share-picker/config.yaml".text = lib.generators.toYAML { } {
          workspaces.clicks = 1;
          windows.clicks = 1;
          outputs = {
            clicks = 1;
            show_label = true;
          };
        };
      };
      portal = {
        enable = true;
        config.common.default = "*";
        config.hyprland = {
          default = [
            "hyprland"
            "gtk"
          ];
          "org.freedesktop.impl.portal.Secret" = [ "oo7-portal" ];
        };
        extraPortals = [
          pkgs.xdg-desktop-portal-gtk
          oo7PortalPatched
        ];
      };
    };

    systemd.user.dbusProxy.services = {
      oo7-daemon.own = [ "org.freedesktop.secrets" ];
      oo7-portal = {
        own = [ "org.freedesktop.impl.portal.desktop.oo7" ];
        talk = [ "org.freedesktop.secrets" ];
        see = [ "org.freedesktop.portal.Desktop" ];
      };
    };

    systemd.user.serviceDropins.xdg-desktop-portal.Service = {
      ExecStart = [
        ""
        "${osConfig.document-portal.package}/libexec/xdg-desktop-portal"
      ];
    };

    systemd.user.services = {
      noctalia.Service.Slice = "session-graphical.slice";
      oo7-daemon = {
        Install.WantedBy = [ "graphical-session.target" ];
        Unit = {
          Description = "Secret service (oo7 implementation)";
          PartOf = [ "graphical-session.target" ];
        };
        Service = {
          ExecStart = "${pkgs.oo7-server}/libexec/oo7-daemon";
          Restart = "on-failure";
          SetCredential = "oo7.keyring-encryption-password:c2a60a099384a9ef625feeae876819cb2e64e9e25787a72b60a55bd6a1be6e8e";
          BusName = "org.freedesktop.secrets";

          NoNewPrivileges = true;
          ProtectSystem = "strict";
          ProtectHome = "read-only";
          PrivateTmp = true;
          PrivateDevices = true;
          DevicePolicy = "closed";
          PrivateNetwork = true;
          PrivateUsers = true;
          ProtectClock = true;
          ProtectHostname = true;
          ProtectKernelLogs = true;
          ProtectKernelModules = true;
          ProtectKernelTunables = true;
          ProtectControlGroups = true;
          ProtectProc = "invisible";
          ProcSubset = "pid";
          LockPersonality = true;
          MemoryDenyWriteExecute = true;
          RestrictNamespaces = true;
          RestrictRealtime = true;
          RestrictSUIDSGID = true;
          KeyringMode = "private";
          ReadWritePaths = [
            "-%D/keyrings"
            "%t"
          ];
          InaccessiblePaths = [ "-/run/dbus/system_bus_socket" ];
          RestrictAddressFamilies = [ "AF_UNIX" ];
          SystemCallArchitectures = "native";
          SystemCallErrorNumber = "EPERM";
          SystemCallFilter = [
            "@system-service"
            "~@privileged"
            "~@resources"
          ];
          UMask = "0077";
        };
      };

      oo7-portal = {
        Install.WantedBy = [ "graphical-session.target" ];
        Unit = {
          Description = "Secret portal service (oo7 implementation)";
          PartOf = [ "graphical-session.target" ];
          After = [ "graphical-session.target" ];
        };
        Service = {
          Type = "dbus";
          BusName = "org.freedesktop.impl.portal.desktop.oo7";
          ExecStart = "${oo7PortalPatched}/libexec/oo7-portal";

          NoNewPrivileges = true;
          ProtectSystem = "strict";
          ProtectHome = "read-only";
          PrivateTmp = true;
          PrivateDevices = true;
          DevicePolicy = "closed";
          PrivateNetwork = true;
          PrivateUsers = true;
          ProtectClock = true;
          ProtectHostname = true;
          ProtectKernelLogs = true;
          ProtectKernelModules = true;
          ProtectKernelTunables = true;
          ProtectControlGroups = true;
          ProtectProc = "invisible";
          ProcSubset = "pid";
          LockPersonality = true;
          MemoryDenyWriteExecute = true;
          RestrictNamespaces = true;
          RestrictRealtime = true;
          RestrictSUIDSGID = true;
          KeyringMode = "private";
          ReadWritePaths = [
            "-%D/keyrings"
            "%t"
          ];
          InaccessiblePaths = [ "-/run/dbus/system_bus_socket" ];
          RestrictAddressFamilies = [ "AF_UNIX" ];
          SystemCallArchitectures = "native";
          SystemCallErrorNumber = "EPERM";
          SystemCallFilter = [
            "@system-service"
            "~@privileged"
            "~@resources"
          ];
          UMask = "0077";
        };
      };
    };

    programs = {
      noctalia = {
        enable = true;
        systemd.enable = true;
        package = pkgs.noctalia.overrideAttrs (prev: {
          patches = (prev.patches or [ ]) ++ [
            ../../../stuff/patches/noctalia-dual-gpu.patch
            ../../../stuff/patches/noctalia-hardware-controls.patch
            ../../../stuff/patches/noctalia-lockscreen-transparent.patch
            ../../../stuff/patches/noctalia-bar-and-motion.patch
            ../../../stuff/patches/noctalia-ui-style.patch
            ../../../stuff/patches/noctalia-cpu-freq.patch
            ../../../stuff/patches/noctalia-suppress-sound.patch
            ../../../stuff/patches/noctalia-nm-iwd-saved-connect.patch
            ../../../stuff/patches/noctalia-logind-session-fallback.patch
          ];
        });
        customPalettes.transparent-blue = {
          id = "transparent-blue";
          name = "Transparent Blue";
          dark = {
            primary = "#2362ba";
            onPrimary = "#ffffff";
            secondary = "#7aa2f7";
            onSecondary = "#0a1120";
            tertiary = "#4575da";
            onTertiary = "#ffffff";
            error = "#ff5e5e";
            onError = "#ffffff";
            surface = "#00000033";
            onSurface = "#dddddd";
            surfaceVariant = "#00000033";
            onSurfaceVariant = "#9bb0c9";
            outline = "#00000000"; # Disabled static non-hover outlines
            shadow = "#000000";
            hover = "#2362ba55";
            onHover = "#ffffff";
            terminal = {
              foreground = "#dddddd";
              background = "#000000";
              selectionFg = "#ffffff";
              selectionBg = "#2362ba";
              cursorText = "#000000";
              cursor = "#7aa2f7";
              normal = {
                black = "#161a22";
                red = "#d78787";
                green = "#a6e3a1";
                yellow = "#fab387";
                blue = "#2362ba";
                magenta = "#cca0e4";
                cyan = "#7aa2f7";
                white = "#dddddd";
              };
              bright = {
                black = "#525866";
                red = "#ff5e5e";
                green = "#a6e3a1";
                yellow = "#fab387";
                blue = "#79b4fc";
                magenta = "#cca0e4";
                cyan = "#7aa2f7";
                white = "#ffffff";
              };
            };
          };
          light = {
            primary = "#2362ba";
            onPrimary = "#ffffff";
            secondary = "#3275a8";
            onSecondary = "#ffffff";
            tertiary = "#4575da";
            onTertiary = "#ffffff";
            error = "#d78787";
            onError = "#ffffff";
            surface = "#00000033";
            onSurface = "#111827";
            surfaceVariant = "#00000033";
            onSurfaceVariant = "#334155";
            outline = "#00000000";
            shadow = "#000000";
            hover = "#2362ba55";
            onHover = "#ffffff";
            terminal = {
              foreground = "#111827";
              background = "#f5f7fb";
              selectionFg = "#ffffff";
              selectionBg = "#2362ba";
              cursorText = "#ffffff";
              cursor = "#2362ba";
              normal = {
                black = "#1e293b";
                red = "#c01c28";
                green = "#26a269";
                yellow = "#d97706";
                blue = "#2362ba";
                magenta = "#8b5cf6";
                cyan = "#0284c7";
                white = "#cbd5e1";
              };
              bright = {
                black = "#64748b";
                red = "#dc2626";
                green = "#16a34a";
                yellow = "#f59e0b";
                blue = "#3b82f6";
                magenta = "#a855f7";
                cyan = "#38bdf8";
                white = "#f8fafc";
              };
            };
          };
        };

        settings = {

          idle = {
            pre_action_fade_seconds = 0;
            behavior.screen-off = {
              enabled = true;
              action = "screen_off";
              timeout = 300;
              locked_timeout = 10;
            };
          };

          storage = {
            key_source = "file";
            # Yes it's intended to be public, I assume my cliphist is unencrypted.
            key_file = "${pkgs.writeText "noctalia-storage.key" "c2a60a099384a9ef625feeae876819cb2e64e9e25787a72b60a55bd6a1be6e8e\n"}";
          };

          theme = {
            source = "custom";
            custom_palette = "transparent-blue";
          };

          wallpaper.default.path = config.theming.wallpaper;

          audio.enable_overdrive = true;
          control_center.calendar.show_events_card = false;
          location.auto_locate = true;
          osd = {
            background_opacity = 0.25;
            border = false;
          };
          system.monitor.gpu_poll_seconds = 1;

          plugins = {
            enabled = [
              "local/vpn"
              "local/privacy"
            ];
            source = [
              {
                name = "official";
                kind = "git";
                location = "https://github.com/noctalia-dev/official-plugins";
                enabled = true;
              }
              {
                name = "community";
                kind = "git";
                location = "https://github.com/noctalia-dev/community-plugins";
                enabled = true;
              }
              {
                name = "local";
                kind = "path";
                location = "${../../../stuff/home/noctalia/plugins}";
                enabled = true;
              }
            ];
          };

          lockscreen = {
            transparent = true;
            background_opacity = 0.05;
          };

          lockscreen_widgets = {
            enabled = true;
            schema_version = 2;
            widget_order = [
              "login_box"
              "clock"
            ];
            grid = {
              cell_size = 16;
              major_interval = 4;
              visible = true;
            };
            widget = {
              login_box = {
                type = "login_box";
                output = "*";
                enabled = true;
                box_width = 810.0;
                box_height = 196.0;
                cx = 800.0;
                cy = 786.0;
                placement_width = 1600.0;
                placement_height = 1000.0;
                rotation = 0.0;
                settings = {
                  background_color = "surface";
                  background_opacity = 0.0;
                  background_radius = 12.0;
                  center_password_text = false;
                  input_opacity = 0.25;
                  input_radius = 6.0;
                  layout = "regular";
                  show_caps_lock = true;
                  show_keyboard_layout = true;
                  show_login_button = true;
                  show_media = true;
                  show_media_controls = true;
                  show_password_reveal = true;
                  show_session_buttons = true;
                  show_unlock_hint = true;
                  show_weather = true;
                };
              };
              clock = {
                type = "clock";
                output = "*";
                enabled = true;
                box_width = 240.0;
                box_height = 96.0;
                cx = 800.0;
                cy = 308.0;
                placement_width = 1600.0;
                placement_height = 1000.0;
                rotation = 0.0;
                settings = {
                  background_opacity = 0.0;
                  format = "{:%H:%M:%S}";
                };
              };
            };
          };

          shell = {
            font_family = "Noto Sans";
            setup_wizard_enabled = false;
            card_borders = false;
            settings_window_translucent = true;
            popup_shadows = false;
            launch_apps_custom_command = "app2unit-wrapped $CMD";

            clipboard_history_max_entries = 10000;
            polkit_agent = true;

            screenshot.directory = "~/Pictures/Screenshots";

            panel = {
              control_center_placement = "floating";
              wallpaper_placement = "floating";
              session_placement = "floating";
              open_near_click_control_center = true;
              open_near_click_session = true;
              open_near_click_launcher = true;
              transparency_mode = "glass";
              background_opacity = 0.05;
              card_opacity = 0.15;
              borders = false;
              shadow = false;
            };

            session.actions = [
              { action = "lock"; }
              {
                action = "logout";
                command = "app2unit -- hyprlogout";
              }
              {
                action = "suspend";
                command = "systemctl suspend";
              }
              {
                action = "reboot";
                command = "app2unit -- gtkshutdown --post-cmd 'systemctl reboot'";
              }
              {
                action = "shutdown";
                command = "app2unit -- gtkshutdown --post-cmd 'systemctl poweroff'";
                variant = "destructive";
              }
            ];

            animation = {
              scroll_speed = 0.2;
              scroll_step = 160.0;
              tab_switch_speed = 1.5;
              workspace_speed = 1.2;
            };
          };

          notification = {
            position = "top_left";
            background_opacity = 0.25;
            show_app_name = false;
          };

          bar.default = {
            position = "top";
            thickness = 32;
            margin_edge = 0;
            margin_ends = 0;
            padding = 0;
            capsule_thickness = 1.0;
            capsule = false;
            background_opacity = 0.0;
            shadow = false;

            start = [ "group:left" ];
            center = [ "group:center" ];
            end = [ "group:right" ];

            capsule_group = [
              {
                id = "left";
                members = [
                  "session"
                  "clock"
                  "workspaces"
                  "privacy"
                  "notifications"
                  "vpn"
                  "tray"
                ];
                fill = "#00000033";
                padding = 10.0;
                radius_top_left = 0.0;
                radius_top_right = 0.0;
                radius_bottom_right = 15.0;
                radius_bottom_left = 0.0;
              }
              {
                id = "center";
                members = [ "active_window" ];
                fill = "#00000033";
                padding = 18.0;
                radius_top_left = 0.0;
                radius_top_right = 0.0;
                radius_bottom_right = 15.0;
                radius_bottom_left = 15.0;
              }
              {
                id = "right";
                members = [
                  "input_volume"
                  "volume"
                  "bluetooth"
                  "network"
                  "battery"
                  "cpu"
                  "control-center"
                ];
                fill = "#00000033";
                padding = 10.0;
                radius_top_left = 0.0;
                radius_top_right = 0.0;
                radius_bottom_right = 0.0;
                radius_bottom_left = 15.0;
              }
            ];
          };

          widget = {
            tray.hide_passive = false;

            control-center = {
              custom_image = "${pkgs.nixos-icons}/share/icons/hicolor/scalable/apps/nix-snowflake-white.svg";
              custom_image_colorize = true;
            };

            workspaces = {
              show_labels = false;
              pill_scale = 0.70;
              active_pill_size = 2.2;
              inactive_pill_size = 0.9;
              persistent_count = 10;
              capsule_radius = 8.0;
              focused_color = "#2362ba";
              occupied_color = "#DDDDDD";
              empty_color = "#555555";
            };

            active_window = {
              icon_size = 18.0;
              min_length = 0.0;
              max_length = 300.0;
            };

            volume.show_label = true;
            battery.show_label = true;
            network.show_label = true;
            vpn.type = "local/vpn:vpn";
            privacy.type = "local/privacy:privacy";

            cpu = {
              type = "sysmon";
              stat = "cpu_usage";
              show_glyph = true;
              show_value = true;
              glyph_position = "after";
            };
          };
        };
      };
    };
  };
}
