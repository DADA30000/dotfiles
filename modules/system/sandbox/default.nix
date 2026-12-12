{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.sandboxing;

  sb-flatpak-portal-pkg = pkgs.stdenv.mkDerivation {
    pname = "sb-flatpak-portal";
    version = "1.0.0";
    dontUnpack = true;
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [ pkgs.glib ];
    buildPhase = ''
      $CC -O2 -Wall -Wextra -Werror \
        $(pkg-config --cflags --libs gio-2.0 gio-unix-2.0) \
        ${../../../stuff/system/sandbox/sb-flatpak-portal.c} \
        -o sb-flatpak-portal
    '';
    installPhase = ''
      mkdir -p $out/libexec $out/share/dbus-1/services
      install -m 0755 sb-flatpak-portal $out/libexec/sb-flatpak-portal
      cat > $out/share/dbus-1/services/org.freedesktop.portal.Flatpak.service <<EOF
      [D-BUS Service]
      Name=org.freedesktop.portal.Flatpak
      Exec=$out/libexec/sb-flatpak-portal
      SystemdService=sb-flatpak-portal.service
      EOF
    '';
  };

  privacy-dbus-watch-pkg = pkgs.stdenv.mkDerivation {
    pname = "privacy-dbus-watch";
    version = "1.0.0";
    dontUnpack = true;
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [ pkgs.glib ];
    buildPhase = ''
      $CC -O2 -Wall -Wextra -Werror \
        $(pkg-config --cflags --libs gio-2.0 gio-unix-2.0) \
        ${../../../stuff/system/sandbox/privacy-dbus-watch.c} \
        -o privacy-dbus-watch
    '';
    installPhase = ''
      mkdir -p $out/bin
      install -m 0755 privacy-dbus-watch $out/bin/privacy-dbus-watch
    '';
  };

  wp-mic-portal-pkg = pkgs.stdenv.mkDerivation {
    pname = "wp-mic-portal";
    version = "1.0.0";
    dontUnpack = true;
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [
      pkgs.wireplumber
      pkgs.glib
      pkgs.pipewire
    ];
    buildPhase = ''
      $CC -shared -fPIC -O2 -Wall -Wextra -Werror \
        $(pkg-config --cflags --libs wireplumber-0.5 gio-2.0) \
        ${../../../stuff/system/sandbox/wp-mic-portal.c} \
        -o libwireplumber-module-mic-portal.so
    '';
    installPhase = ''
      mkdir -p $out/lib/wireplumber-0.5 \
        $out/share/wireplumber/scripts/lib \
        $out/share/wireplumber/scripts/client \
        $out/share/wireplumber/scripts/linking
      cp libwireplumber-module-mic-portal.so $out/lib/wireplumber-0.5/
      cp ${../../../stuff/system/sandbox/sandbox-utils.lua} \
        $out/share/wireplumber/scripts/lib/sandbox-utils.lua
      cp ${../../../stuff/system/sandbox/wp-sandbox-access.lua} \
        $out/share/wireplumber/scripts/client/wp-sandbox-access.lua
      cp ${../../../stuff/system/sandbox/wp-mic-portal.lua} \
        $out/share/wireplumber/scripts/linking/wp-mic-portal.lua
    '';
  };

  restrictedAccessNames = lib.concatMap (
    micSuffix:
    map (streamSuffix: "restricted${micSuffix}${streamSuffix}") [
      ""
      "-stream-portal"
      "-stream"
    ]
  ) [
    ""
    "-nomic"
    "-mic-portal"
  ];

  pipewireRestrictedSocketConfig = {
    "module.protocol-native.args".sockets = [
      { name = "pipewire-0"; }
      { name = "pipewire-0-manager"; }
    ]
    ++ map (a: { name = "pipewire-0-${a}"; }) restrictedAccessNames;
    "module.access.args"."access.socket" = {
      "pipewire-0" = "unrestricted";
      "pipewire-0-manager" = "manager";
    }
    // lib.listToAttrs (map (a: lib.nameValuePair "pipewire-0-${a}" a) restrictedAccessNames);
    "context.objects" = [
      {
        factory = "adapter";
        args = {
          "factory.name" = "support.null-audio-sink";
          "media.class" = "Audio/Source/Virtual";
          "node.name" = "sandbox-null-mic";
          "node.description" = "Silent Microphone (Denied)";
          "audio.position" = [
            "FL"
            "FR"
          ];
          "priority.session" = 0;
        };
      }
    ];
  };

  pipewirePulseRestrictedSocketConfig = {
    "pulse.properties"."server.address" = [
      "unix:native"
    ]
    ++ map (a: {
      address = "unix:${a}";
      "client.access" = a;
    }) restrictedAccessNames;
    "pulse.rules" = [
      {
        matches =
          map (a: { "pipewire.client.access" = a; }) (
            lib.remove "restricted-nomic" restrictedAccessNames ++ [ "flatpak" ]
          );
        actions.quirks = [
          "block-source-volume"
          "block-sink-volume"
        ];
      }
      {
        matches = [
          { "pipewire.client.access" = "restricted-nomic"; }
        ];
        actions.quirks = [
          "block-source-volume"
          "block-sink-volume"
          "block-record-stream"
        ];
      }
    ];
  };

  wireplumberRestrictedPermissionsConfig = {
    "access.rules" = [
      {
        # Grant WirePlumber PW_PERM_L so it can link sandboxed streams to nodes
        # that sandboxed clients are not allowed to see or link directly.
        matches = [
          {
            "pipewire.sec.socket" = "pipewire-0-manager";
            "application.name" = "~WirePlumber.*";
          }
        ];
        actions.update-props.default_permissions = "rwxml";
      }
    ];
  };

  wireplumberRestrictedPermissionsText = ''
    access.rules = ${builtins.toJSON wireplumberRestrictedPermissionsConfig."access.rules"}
    wireplumber.components = [
      {
        name = libwireplumber-module-mic-portal
        type = module
        provides = api.mic-portal
        requires = [ support.dbus ]
      }
      {
        name = client/wp-sandbox-access.lua
        type = script/lua
        provides = script.client.access-sandbox
        requires = [ api.mic-portal ]
        wants = [ support.portal-permissionstore ]
      }
      {
        name = linking/wp-mic-portal.lua
        type = script/lua
        provides = hooks.linking.mic-portal
        requires = [ api.mic-portal ]
      }
    ]
    wireplumber.profiles = {
      main = {
        script.client.access-sandbox = required
        hooks.linking.mic-portal = required
      }
    }
  '';

  wireplumberRestrictedPermissionsPkg = pkgs.writeTextDir "share/wireplumber/wireplumber.conf.d/99-restricted-permissions.conf" wireplumberRestrictedPermissionsText;
in
{
  options.sandboxing.enable = lib.mkEnableOption "app sandboxing (PipeWire & WirePlumber audio portals)";

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ privacy-dbus-watch-pkg ];

    services = {
      dbus.packages = [ sb-flatpak-portal-pkg ];
      pipewire = {
        package = pkgs.pipewire.overrideAttrs (old: {
          patches = (old.patches or [ ]) ++ [
            ../../../stuff/patches/pipewire-quirk-block-mute.patch
            ../../../stuff/patches/pipewire-pulse-socket-access.patch
            ../../../stuff/patches/pipewire-link-port-permissions.patch
            ../../../stuff/patches/pipewire-pulse-protect-props.patch
            ../../../stuff/patches/pipewire-access-manager-and-client-access.patch
            ../../../stuff/patches/pipewire-sandbox-sync-and-portal-gate.patch
            ../../../stuff/patches/pipewire-sandbox-identity-and-stream-audio.patch
          ];
        });
        wireplumber = {
          package = pkgs.wireplumber.overrideAttrs (old: {
            postInstall = (old.postInstall or "") + ''
              ln -s ${wp-mic-portal-pkg}/lib/wireplumber-0.5/libwireplumber-module-mic-portal.so \
                $out/lib/wireplumber-0.5/libwireplumber-module-mic-portal.so
              mkdir -p $out/share/wireplumber/scripts/lib \
                $out/share/wireplumber/scripts/client \
                $out/share/wireplumber/scripts/linking
              ln -s ${wp-mic-portal-pkg}/share/wireplumber/scripts/lib/sandbox-utils.lua \
                $out/share/wireplumber/scripts/lib/sandbox-utils.lua
              ln -s ${wp-mic-portal-pkg}/share/wireplumber/scripts/client/wp-sandbox-access.lua \
                $out/share/wireplumber/scripts/client/wp-sandbox-access.lua
              ln -s ${wp-mic-portal-pkg}/share/wireplumber/scripts/linking/wp-mic-portal.lua \
                $out/share/wireplumber/scripts/linking/wp-mic-portal.lua
            '';
          });
          configPackages = [ wireplumberRestrictedPermissionsPkg ];
        };
        extraConfig = {
          pipewire."99-restricted-socket" = pipewireRestrictedSocketConfig;
          pipewire-pulse."99-restricted-socket" = pipewirePulseRestrictedSocketConfig;
        };
      };
    };

    systemd.user.sockets.sb-sandbox-id = {
      description = "sb-run Sandbox Identity Lookup Socket";
      wantedBy = [ "sockets.target" ];
      before = [
        "pipewire.service"
        "pipewire-pulse.service"
      ];
      socketConfig = {
        ListenStream = "%t/sb-sandbox-id.sock";
        SocketMode = "0600";
        Service = "sb-flatpak-portal.service";
      };
    };

    systemd.user.services.sb-flatpak-portal = {
      description = "sb-run Flatpak Portal Relay";
      partOf = [ "graphical-session.target" ];
      requires = [
        "dbus.service"
        "sb-sandbox-id.socket"
      ];
      after = [
        "dbus.service"
        "sb-sandbox-id.socket"
      ];
      serviceConfig = {
        Type = "dbus";
        BusName = "org.freedesktop.portal.Flatpak";
        Sockets = [ "sb-sandbox-id.socket" ];
        ExecStart = "${sb-flatpak-portal-pkg}/libexec/sb-flatpak-portal";
        Restart = "on-failure";
        RestartSec = "1s";

        # Keep in the host user namespace (no PrivateTmp/Protect* mount isolation)
        # so reading /proc/<pid>/root/.sb-sandbox of sibling user processes is permitted.
        NoNewPrivileges = true;
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        RestrictNamespaces = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        KeyringMode = "private";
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
}
