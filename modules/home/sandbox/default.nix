{
  lib,
  pkgs,
  config,
  osConfig,
  ...
}:
let
  staticBwrap = pkgs.pkgsStatic.bubblewrap;
  patchedStaticDbusProxy = pkgs.pkgsStatic.xdg-dbus-proxy.overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [
      ../../../stuff/patches/xdg-dbus-proxy-unicast-signals.patch
    ];
  });

  staticDbusProxy =
    pkgs.runCommand "xdg-dbus-proxy"
      {
        nativeBuildInputs = [
          pkgs.nukeReferences
          pkgs.removeReferencesTo
        ];
      }
      ''
        mkdir -p $out/bin
        cp ${patchedStaticDbusProxy}/bin/xdg-dbus-proxy $out/bin/
        remove-references-to -t ${pkgs.pkgsStatic.glib.dev} $out/bin/xdg-dbus-proxy
        remove-references-to -t ${pkgs.pkgsStatic.glib.out} $out/bin/xdg-dbus-proxy
        ${pkgs.nukeReferences}/bin/nuke-refs $out/bin/xdg-dbus-proxy
        chmod +x $out/bin/xdg-dbus-proxy
      '';

  processes_to_proxy = osConfig.sing-box.processes_to_proxy;

  sing-box-sandbox-config = (pkgs.formats.json { }).generate "sing-box-sandbox-config" {
    log.level = "info";
    log.timestamp = true;
    route = {
      final = "direct";
      rules = [
        {
          action = "sniff";
        }
        {
          inbound = [
            "dns-in"
            "dns-in6"
          ];
          outbound = "direct";
        }
        {
          port = [ 53 ];
          outbound = "direct";
        }
        {
          ip_cidr = [
            "127.0.0.0/8"
            "::1/128"
          ];
          outbound = "real-direct";
        }
        {
          outbound = "to-host-vpn";
          process_name = processes_to_proxy;
        }
      ];
    };
    inbounds = [
      {
        type = "direct";
        tag = "dns-in";
        listen = "127.0.0.1";
        listen_port = 53;
      }
      {
        type = "direct";
        tag = "dns-in6";
        listen = "::1";
        listen_port = 53;
      }
      {
        type = "tun";
        tag = "tun-in";
        interface_name = "sb-net";
        address = [
          "172.19.0.5/30"
          "fd00::5/126"
        ];
        auto_route = true;
        strict_route = true;
        auto_redirect = true;
        stack = "system";
        mtu = 1480;
      }
    ];
    outbounds = [
      {
        type = "vless";
        tag = "to-host-vpn";
        server = "127.0.0.1";
        server_port = 1919;
        uuid = "a1c0d4be-6c12-485c-8515-4451ee91ddc3";
      }
      {
        type = "vless";
        tag = "direct";
        server = "127.0.0.1";
        server_port = 2121;
        uuid = "a1c0d4be-6c12-485c-8515-4451ee91ddc3";
      }
      {
        tag = "real-direct";
        type = "direct";
      }
    ];
  };

  sing-box-lite =
    (pkgs.sing-box.override {
      withNaiveOutbound = false;
      withStaticCronet = false;
    }).overrideAttrs
      (prev: {
        ldflags = (prev.ldflags or [ ]) ++ [
          "-s"
          "-w"
        ];
        tags = [
          "with_inbound_tun"
          "with_outbound_vless"
          "with_outbound_direct"
          "with_local_interceptor"
        ];
      });

  pasta-pkg = pkgs.passt.overrideAttrs (old: {
    patches = (old.patches or [ ]) ++ [
      ../../../stuff/patches/passt-fix-user-namespace-detection.patch
    ];
  });

  pw-portal-shim-pkg = pkgs.stdenv.mkDerivation {
    pname = "pw-portal-shim";
    version = "1.0.0";
    src = ../../../stuff/home/sandbox/pw-portal-shim.c;
    dontUnpack = true;
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [
      pkgs.dbus
      pkgs.pipewire
    ];
    buildPhase = ''
      $CC -shared -fPIC -O2 -Wall \
        -DPW_V4L2_PATH=\"${pkgs.pipewire}/lib/pipewire-0.3/v4l2/libpw-v4l2.so\" \
        $(pkg-config --cflags --libs dbus-1 libpipewire-0.3) \
        -ldl $src -o libpw-portal-shim.so
    '';
    installPhase = ''
      mkdir -p $out/lib $out/bin
      cp libpw-portal-shim.so $out/lib/
      cat << EOF > $out/bin/pw-portal-v4l2
      #!/bin/sh
      SHIM="$out/lib/libpw-portal-shim.so"
      export LD_PRELOAD="\$SHIM\''${LD_PRELOAD:+:\$LD_PRELOAD}"
      export ZYPAK_LD_PRELOAD="\$SHIM\''${ZYPAK_LD_PRELOAD:+:\$ZYPAK_LD_PRELOAD}"
      exec "\$@"
      EOF
      chmod +x $out/bin/pw-portal-v4l2
    '';
  };

  zypakPkg = pkgs.stdenv.mkDerivation {
    pname = "zypak";
    version = "2025.09";
    src = pkgs.fetchFromGitHub {
      owner = "refi64";
      repo = "zypak";
      rev = "v2025.09";
      fetchSubmodules = true;
      hash = "sha256-j0QjbwRnUDx4GDkzA/A9+usAwZzzS0caQnPti/x8vEU=";
    };
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [
      pkgs.systemdLibs
      pkgs.dbus
    ];
    postPatch = ''
      substituteInPlace Makefile \
        --replace-fail '$(shell git describe --tags --dirty)' 'v2025.09'
      substituteInPlace zypak-wrapper.sh \
        --replace-fail '#!/usr/bin/bash' '#!${pkgs.bash}/bin/bash'
      for f in src/preload/host/spawn_strategy/initialize.cc src/preload/host/mimic_strategy/initialize.cc; do
        substituteInPlace "$f" \
          --replace-fail 'Env::Clear("LD_PRELOAD");' \
            'if (auto p = Env::Get(Env::kZypakSettingLdPreload); p && !p->empty()) { Env::Set("LD_PRELOAD", *p); } else { Env::Clear("LD_PRELOAD"); }'
      done
    '';
    makeFlags = [ "FLATPAK_DEST=$(out)" ];
  };

  syscallsJson = pkgs.runCommand "sb-syscalls.json" { nativeBuildInputs = [ pkgs.python3 ]; } ''
    python3 - "${pkgs.linuxHeaders}/include/asm/unistd_64.h" "${pkgs.linuxHeaders}/include/asm/unistd_32.h" "$out" << 'EOF'
    import json, re, sys

    def parse_header(path):
        res = {}
        with open(path, "r") as f:
            for line in f:
                m = re.match(r"^\s*#define\s+__NR_([a-zA-Z0-9_]+)\s+(\d+)\s*$", line)
                if m:
                    res[m.group(1)] = int(m.group(2))
        return res

    data = {
        "x86_64": parse_header(sys.argv[1]),
        "x86": parse_header(sys.argv[2]),
    }
    with open(sys.argv[3], "w") as out:
        json.dump(data, out, sort_keys=True)
    EOF
  '';

  waylandProtocolsJson =
    pkgs.runCommand "sb-wayland-protocols.json" { nativeBuildInputs = [ pkgs.python3 ]; }
      ''
        python3 - "${pkgs.wayland.src}" "${pkgs.wayland-protocols}/share/wayland-protocols" "${pkgs.hyprland-protocols}/share/hyprland-protocols" "$out" << 'EOF'
        import json, os, sys, tarfile, xml.etree.ElementTree as ET

        wayland_tar, wp_dir, hp_dir, out_path = sys.argv[1:5]
        xml_docs = []
        with tarfile.open(wayland_tar) as tf:
            for m in tf.getmembers():
                if m.name.endswith("/protocol/wayland.xml"):
                    xml_docs.append(ET.fromstring(tf.extractfile(m).read()))
                    break

        for root_dir in (wp_dir, hp_dir):
            if os.path.isdir(root_dir):
                for cur, _, files in sorted(os.walk(root_dir)):
                    for fn in sorted(files):
                        if fn.endswith(".xml"):
                            xml_docs.append(ET.parse(os.path.join(cur, fn)).getroot())

        def encode_msg(msg):
            flags = "D" if msg.attrib.get("type") == "destructor" else ""
            parts = []
            for arg in msg.findall("arg"):
                t = arg.attrib["type"]
                if t in ("int", "uint", "fixed", "object"):
                    parts.append("4")
                elif t == "string":
                    parts.append("s")
                elif t == "array":
                    parts.append("a")
                elif t == "fd":
                    parts.append("h")
                elif t == "new_id":
                    iface = arg.attrib.get("interface", "")
                    parts.append(f"n:{iface}" if iface else "N")
                else:
                    raise ValueError(f"Unknown arg type {t}")
            return f"{flags}|{','.join(parts)}"

        ifaces = {}
        for root in xml_docs:
            for iface in root.findall("interface"):
                name = iface.attrib["name"]
                if name in ifaces:
                    continue
                ifaces[name] = {
                    "req": [encode_msg(r) for r in iface.findall("request")],
                    "ev": [encode_msg(e) for e in iface.findall("event")],
                }

        ifaces.setdefault("wl_drm", {
            "req": ["|4", "|n:wl_buffer,4,4,4,4,4", "|n:wl_buffer,4,4,4,4,4,4,4,4,4,4", "|n:wl_buffer,h,4,4,4,4,4,4,4,4,4"],
            "ev": ["|s", "|4", "|", "|4"],
        })
        ifaces.setdefault("org_kde_kwin_server_decoration_manager", {
            "req": ["|n:org_kde_kwin_server_decoration,4"],
            "ev": ["|4"],
        })
        ifaces.setdefault("org_kde_kwin_server_decoration", {
            "req": ["D|", "|4"],
            "ev": ["|4"],
        })

        with open(out_path, "w") as out:
            json.dump({"interfaces": ifaces}, out, separators=(",", ":"), sort_keys=True)
        EOF
      '';

  portal-xdg-open = pkgs.writeShellScriptBin "xdg-open" ''
    set -euo pipefail
    uri="''${1:-}"
    [ -n "$uri" ] || exit 1

    gdbus_bin="${pkgs.glib.bin}/bin/gdbus"
    open_local_file() {
      local target="$1"
      [ -e "$target" ] || exit 1
      exec 3< "$target"
      exec "$gdbus_bin" call --session \
        --dest org.freedesktop.portal.Desktop \
        --object-path /org/freedesktop/portal/desktop \
        --method org.freedesktop.portal.OpenURI.OpenFile \
        "" 3 "{}"
    }

    case "$uri" in
      file://*)
        path="''${uri#file://localhost}"
        path="''${path#file://}"
        path="''${path%%#*}"
        path="''${path%%\?*}"
        path="$(printf '%b' "$(printf '%s' "$path" | ${pkgs.gnused}/bin/sed -e 's/\\/\\\\/g' -e 's/%\([0-9a-fA-F]\{2\}\)/\\x\1/g')")"
        open_local_file "$path"
        ;;
      *)
        if [ -e "$uri" ]; then
          open_local_file "$uri"
        fi
        case "$uri" in
          [a-zA-Z]*:*)
            exec "$gdbus_bin" call --session \
              --dest org.freedesktop.portal.Desktop \
              --object-path /org/freedesktop/portal/desktop \
              --method org.freedesktop.portal.OpenURI.OpenURI \
              "" "$uri" "{}"
            ;;
          *)
            exit 1
            ;;
        esac
        ;;
    esac
  '';

  portalExtraMimeTypes = lib.filter (s: s != "" && !(lib.hasInfix "*" s)) (
    builtins.attrNames config.xdg.mimeApps.defaultApplications
    ++ [
      "x-scheme-handler/about"
      "x-scheme-handler/file"
      "x-scheme-handler/ftp"
      "x-scheme-handler/ftps"
      "x-scheme-handler/http"
      "x-scheme-handler/https"
      "x-scheme-handler/mailto"
      "x-scheme-handler/unknown"
    ]
  );

  portal-files =
    pkgs.runCommand "portal-files"
      {
        nativeBuildInputs = [
          pkgs.desktop-file-utils
          pkgs.python3
        ];
        extraMimeTypes = lib.concatStringsSep "\n" portalExtraMimeTypes;
        passAsFile = [ "extraMimeTypes" ];
      }
      ''
        mkdir -p "$out/applications"
        python3 - "${pkgs.shared-mime-info}/share/mime/types" "$extraMimeTypesPath" "${portal-xdg-open}/bin/xdg-open" "$out" << 'PYEOF'
        import os, sys

        shared_path, extra_path, xdg_open, out_dir = sys.argv[1:5]
        types = set()
        for path in (shared_path, extra_path):
            with open(path, "r") as f:
                for line in f:
                    t = line.strip()
                    if t and "*" not in t:
                        types.add(t)

        sorted_types = sorted(types)
        with open(os.path.join(out_dir, "applications", "nixpak-portal.desktop"), "w") as f:
            f.write(
                "[Desktop Entry]\n"
                "Type=Application\n"
                "Name=Nixpak Portal\n"
                f"Exec={xdg_open} %u\n"
                f"MimeType={';'.join(sorted_types)};\n"
            )
        with open(os.path.join(out_dir, "mimeapps.list"), "w") as f:
            f.write("[Default Applications]\n")
            for t in sorted_types:
                f.write(f"{t}=nixpak-portal.desktop\n")
        PYEOF
        ln -s ../mimeapps.list "$out/applications/mimeapps.list"
        update-desktop-database "$out/applications" 2>/dev/null
      '';

  seccompActionType = lib.types.enum [
    "eperm"
    "enosys"
    "eacces"
    "einval"
    "enotsup"
    "kill"
    "trap"
  ];

  seccompNotifyType = lib.types.enum [
    "none"
    "log"
    "notify"
    "notify_log"
  ];

  notifyUrgencyType = lib.types.enum [
    "low"
    "normal"
    "critical"
  ];

  mkNotifySettingsType =
    defaults:
    lib.types.submodule {
      options = {
        urgency = lib.mkOption {
          type = notifyUrgencyType;
          default = defaults.urgency;
          description = "Notification urgency level (low, normal, critical).";
        };
        timeout_ms = lib.mkOption {
          type = lib.types.ints.unsigned;
          default = defaults.timeout_ms;
          description = "Notification timeout in milliseconds (0 uses daemon default).";
        };
        sound = lib.mkOption {
          type = lib.types.bool;
          default = defaults.sound;
          description = "Allow notification sound (false sets suppress-sound=true).";
        };
      };
    };

  mkClipboardFilterType =
    defaults:
    lib.types.submodule {
      options = {
        enable = lib.mkOption {
          type = lib.types.bool;
          default = defaults.enable;
          description = "Enable Wayland clipboard and primary-selection filtering.";
        };
        notify = lib.mkOption {
          type = lib.types.submodule {
            options = {
              enable = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.enable;
                description = "Enable desktop notifications for Wayland clipboard reads.";
              };
              urgency = lib.mkOption {
                type = notifyUrgencyType;
                default = defaults.notify.urgency;
                description = "Notification urgency level (low, normal, critical).";
              };
              timeout_ms = lib.mkOption {
                type = lib.types.ints.unsigned;
                default = defaults.notify.timeout_ms;
                description = "Notification timeout in milliseconds (0 uses daemon default).";
              };
              sound = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.sound;
                description = "Allow notification sound (false sets suppress-sound=true).";
              };
              external = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.external;
                description = "Notify when reading un-gated external clipboard data (when self.enable is false).";
              };
              blocked = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.blocked;
                description = "Notify when a clipboard read attempt is blocked.";
              };
              portal = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.portal;
                description = "Notify when an external clipboard read is approved via portal.";
              };
              key_combo = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.key_combo;
                description = "Notify when an external clipboard read is unlocked via key_combo.";
              };
              self = lib.mkOption {
                type = lib.types.bool;
                default = defaults.notify.self;
                description = "Notify when reading clipboard data copied by the same app_id.";
              };
            };
          };
          default = { };
          description = "Clipboard read notification policy and formatting.";
        };
        self = lib.mkOption {
          type = lib.types.submodule {
            options = {
              enable = lib.mkOption {
                type = lib.types.bool;
                default = defaults.self.enable;
                description = "Restrict reads by default to offers tagged with the same app_id.";
              };
              portal = lib.mkOption {
                type = lib.types.submodule {
                  options = {
                    enable = lib.mkOption {
                      type = lib.types.bool;
                      default = defaults.self.portal.enable;
                      description = "Prompt via XDG AccessDialog portal for unauthorized clipboard reads.";
                    };
                    timeout_ms = lib.mkOption {
                      type = lib.types.ints.unsigned;
                      default = defaults.self.portal.timeout_ms;
                      description = "Duration in milliseconds that an approved portal clipboard grant remains valid for the current selection.";
                    };
                  };
                };
                default = { };
                description = "Portal prompt fallback configuration under self isolation.";
              };
              key_combo = lib.mkOption {
                type = lib.types.submodule {
                  options = {
                    enable = lib.mkOption {
                      type = lib.types.bool;
                      default = defaults.self.key_combo.enable;
                      description = "Unlock external clipboard reads when a matching input combo is triggered inside the proxy.";
                    };
                    combos = lib.mkOption {
                      type = lib.types.listOf lib.types.str;
                      default = defaults.self.key_combo.combos;
                      description = "Keyboard/mouse combinations that unlock clipboard reads (e.g. \"Ctrl + V\", \"MouseMiddle\").";
                    };
                    timeout_ms = lib.mkOption {
                      type = lib.types.ints.unsigned;
                      default = defaults.self.key_combo.timeout_ms;
                      description = "Post-release 1-paste and distinct-MIME drain timeout in milliseconds.";
                    };
                  };
                };
                default = { };
                description = "In-proxy keyboard/mouse combo unlock configuration.";
              };
            };
          };
          default = { };
          description = "Self-clipboard isolation and unlock rules.";
        };
      };
    };

  seccompFieldDescriptions = {
    timestamp = "Include UTC timestamp.";
    app_id = "Include application ID.";
    pid = "Include caller process ID.";
    comm = "Include caller thread/process name (/proc/<pid>/comm).";
    exe = "Include caller executable path (/proc/<pid>/exe).";
    arch = "Include syscall architecture (x86_64/x86).";
    nr = "Include numeric syscall ID alongside name.";
    action = "Include enforcement action (eperm, enosys, etc.).";
    count = "Include repeat occurrence counter.";
    ip = "Include instruction pointer address.";
    ip_location = "Include mapped binary/library+offset for instruction pointer (/proc/<pid>/maps).";
    args = "Include raw syscall register arguments.";
  };

  mkSeccompFieldsType =
    defaults:
    lib.types.submodule {
      options = lib.mapAttrs (
        name: description:
        lib.mkOption {
          type = lib.types.bool;
          default = defaults.${name};
          inherit description;
        }
      ) seccompFieldDescriptions;
    };

  mkDenyBucketType =
    notifyName:
    lib.types.submodule {
      options = {
        eperm = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules failing with EPERM under notify=${notifyName}.";
        };
        enosys = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules failing with ENOSYS under notify=${notifyName}.";
        };
        eacces = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules failing with EACCES under notify=${notifyName}.";
        };
        einval = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules failing with EINVAL under notify=${notifyName}.";
        };
        enotsup = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules failing with ENOTSUP under notify=${notifyName}.";
        };
        kill = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules terminating the process with SIGKILL under notify=${notifyName}.";
        };
        trap = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Syscall rules trapping the process with SIGSYS under notify=${notifyName}.";
        };
      };
    };

  mkDbusPolicyOptions = kind: {
    talks = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "${kind} D-Bus names allowed for --talk.";
    };
    owns = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "${kind} D-Bus names allowed for --own.";
    };
    sees = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "${kind} D-Bus names allowed for --see.";
    };
    calls = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "${kind} D-Bus --call filter rules.";
    };
    extra_args = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Extra raw arguments passed to xdg-dbus-proxy for ${kind} bus.";
    };
  };

  sandboxConfigModule =
    { config, ... }:
    {
      options = {
        network = lib.mkOption {
          type = lib.types.enum [
            "off"
            "sandboxed"
            "singbox"
            "passthrough"
          ];
          default = "sandboxed";
          description = "Network isolation mode.";
        };
        wayland = lib.mkOption {
          type = lib.types.submodule {
            options = {
              mode = lib.mkOption {
                type = lib.types.enum [
                  "off"
                  "sandboxed"
                  "passthrough"
                ];
                default = "sandboxed";
                description = "Wayland display access mode.";
              };
              clipboard_filter = lib.mkOption {
                type = mkClipboardFilterType cfg.wayland.clipboard_filter;
                default = { };
                description = "Wayland clipboard and primary-selection filtering configuration.";
              };
            };
          };
          default = { };
          description = "Wayland display and clipboard filter configuration.";
        };
        x11 = lib.mkOption {
          type = lib.types.enum [
            "off"
            "sandboxed"
            "passthrough"
            "dir"
          ];
          default = "off";
          description = "X11 display access mode.";
        };
        x11_dir = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          description = "Host X11 socket directory (.X11-unix) mounted read-only at /tmp/.X11-unix with DISPLAY=:0 when x11 = \"dir\".";
        };
        pulse = lib.mkOption {
          type = lib.types.enum [
            "off"
            "sandboxed"
            "passthrough"
          ];
          default = "sandboxed";
          description = "PulseAudio access mode.";
        };
        pipewire = lib.mkOption {
          type = lib.types.enum [
            "off"
            "sandboxed"
            "passthrough"
          ];
          default = "sandboxed";
          description = "PipeWire access mode.";
        };
        microphone = lib.mkOption {
          type = lib.types.enum [
            "off"
            "portal"
            "allow"
          ];
          default = "off";
          description = "Microphone capture policy for sandboxed PulseAudio/PipeWire.";
        };
        stream_audio = lib.mkOption {
          type = lib.types.enum [
            "off"
            "portal"
            "allow"
          ];
          default = "off";
          description = "Application stream audio capture policy for sandboxed PulseAudio/PipeWire.";
        };
        webcam = lib.mkOption {
          type = lib.types.enum [
            "off"
            "portal"
            "auto"
          ];
          default = "off";
          description = "Webcam access mode.";
        };
        shm = lib.mkOption {
          type = lib.types.enum [
            "sandboxed"
            "tmpfs"
            "passthrough"
            "dir"
          ];
          default = "sandboxed";
          description = "/dev/shm isolation mode.";
        };
        shm_dir = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          description = "Host directory bind-mounted at /dev/shm when shm = \"dir\".";
        };
        tmp = lib.mkOption {
          type = lib.types.enum [
            "sandboxed"
            "tmpfs"
            "passthrough"
            "dir"
          ];
          default = "sandboxed";
          description = "/tmp isolation mode.";
        };
        tmp_dir = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          description = "Host directory bind-mounted at /tmp when tmp = \"dir\".";
        };
        gpu = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Enable GPU / 3D hardware acceleration binds.";
        };
        gamepad = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Enable /dev/input gamepad binds.";
        };
        landlock = lib.mkOption {
          type = lib.types.bool;
          default = true;
          description = "Enable Landlock signal scoping.";
        };
        portals = lib.mkOption {
          type = lib.types.bool;
          default = true;
          description = "Enable XDG portal integration (xdg-open shim and mimeapps.list).";
        };
        tmpfs = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Use ephemeral runtime home directory cleaned up on exit.";
        };
        share_pid = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Share host PID namespace.";
        };
        share_ipc = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Share host IPC namespace.";
        };
        vpnify = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Wrap sandbox execution inside vpnify.";
        };
        flatpak_info = lib.mkOption {
          type = lib.types.bool;
          default = true;
          description = "Mount /.flatpak-info metadata for portal/PipeWire client identification.";
        };
        flatpak_portal = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Enable org.freedesktop.portal.Flatpak sub-sandbox portal support.";
        };
        cli = lib.mkOption {
          type = lib.types.bool;
          default = false;
          description = "Default to CLI mode (foreground stdio/TTY forwarding).";
        };

        dbus = lib.mkOption {
          type = lib.types.submodule {
            options = {
              mode = lib.mkOption {
                type = lib.types.enum [
                  "off"
                  "sandboxed"
                  "passthrough"
                ];
                default = "sandboxed";
                description = "Session D-Bus access mode.";
              };
            }
            // mkDbusPolicyOptions "Session";
          };
          default = { };
          description = "Session D-Bus proxy configuration.";
        };

        system_dbus = lib.mkOption {
          type = lib.types.submodule {
            options = {
              enable = lib.mkOption {
                type = lib.types.bool;
                default = false;
                description = "Enable filtered system D-Bus proxy.";
              };
            }
            // mkDbusPolicyOptions "System";
          };
          default = { };
          description = "System D-Bus proxy configuration.";
        };

        seccomp = lib.mkOption {
          type = lib.types.submodule {
            options = {
              enable = lib.mkOption {
                type = lib.types.bool;
                default = true;
                description = "Master toggle for seccomp syscall filtering.";
              };
              notify_settings = lib.mkOption {
                type = mkNotifySettingsType cfg.seccomp.notify_settings;
                default = { };
                description = "Desktop notification settings for seccomp alerts.";
              };
              fields = lib.mkOption {
                type = mkSeccompFieldsType cfg.seccomp.fields;
                default = { };
                description = "Fields included in seccomp logs and desktop notifications.";
              };
              arch = lib.mkOption {
                type = lib.types.submodule {
                  options = lib.genAttrs [ "x86_64" "x86" ] (
                    archName:
                    lib.mkOption {
                      type = lib.types.submodule {
                        options = {
                          enable = lib.mkOption {
                            type = lib.types.bool;
                            default = archName == "x86_64";
                            description = "Enable syscalls for ${archName} when seccomp is enabled (false blocks all syscalls for ${archName}).";
                          };
                          action = lib.mkOption {
                            type = seccompActionType;
                            default = cfg.seccomp.action;
                            description = "Default action for blocked ${archName} syscalls (eperm, enosys, eacces, einval, enotsup, kill, trap; defaults to sandboxing.seccomp.action).";
                          };
                          notify = lib.mkOption {
                            type = seccompNotifyType;
                            default = cfg.seccomp.notify;
                            description = "Default reporting mode for blocked ${archName} syscalls (none, log, notify, notify_log; defaults to sandboxing.seccomp.notify).";
                          };
                          allow = lib.mkOption {
                            type = lib.types.listOf lib.types.str;
                            default = [ ];
                            description = "Seccomp allow rules for ${archName}; empty list when enabled switches ${archName} to denylist mode.";
                          };
                          deny = lib.mkOption {
                            type = lib.types.submodule {
                              options = {
                                none = lib.mkOption {
                                  type = mkDenyBucketType "none";
                                  default = { };
                                  description = "In-BPF silent deny rules.";
                                };
                                log = lib.mkOption {
                                  type = mkDenyBucketType "log";
                                  default = { };
                                  description = "Log-only deny rules.";
                                };
                                notify = lib.mkOption {
                                  type = mkDenyBucketType "notify";
                                  default = { };
                                  description = "Desktop-notification deny rules.";
                                };
                                notify_log = lib.mkOption {
                                  type = mkDenyBucketType "notify_log";
                                  default = { };
                                  description = "Desktop-notification and log deny rules.";
                                };
                              };
                            };
                            default = { };
                            description = "Explicit ${archName} seccomp deny rules grouped by notify and action.";
                          };
                        };
                      };
                      default = { };
                      description = "Seccomp policy for the ${archName} architecture.";
                    }
                  );
                };
                default = { };
                description = "Per-architecture seccomp policies (x86_64, x86).";
              };
            };
          };
          default = { };
          description = "Seccomp filter configuration.";
        };

        binds = lib.mkOption {
          type = lib.types.submodule {
            options = {
              rw = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Read-write bind mounts.";
              };
              ro = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Read-only bind mounts.";
              };
              dev = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Device bind mounts (--dev-bind-try).";
              };
              mkdir = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Directories created inside the sandbox (--dir).";
              };
            };
          };
          default = { };
          description = "Custom bind mounts and directories.";
        };

        env = lib.mkOption {
          type = lib.types.attrsOf (lib.types.nullOr lib.types.str);
          default = { };
          description = "Environment variables injected into or unset (null) inside the sandbox.";
        };
        bridges = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "TCP socket bridge rules for rust-bridge (from|to:[addr:]ports, e.g. to:127.0.0.1:[57343,27060]).";
        };
        bwrap_args = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Raw extra arguments passed to bwrap.";
        };
        bins = lib.mkOption {
          type = lib.types.attrsOf lib.types.str;
          default = { };
          description = "Helper binary paths map.";
        };
        paths = lib.mkOption {
          type = lib.types.submodule {
            options = {
              ro_system_paths = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "System paths mounted read-only.";
              };
              user_theme_subpaths = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Home subpaths mounted read-only.";
              };
              xdg_config_subpaths = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "XDG_CONFIG_HOME subpaths mounted read-only.";
              };
              xdg_data_subpaths = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "XDG_DATA_HOME subpaths mounted read-only.";
              };
              nvidia_nodes = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "NVIDIA device nodes bound when gpu is enabled.";
              };
              gpu_dev_nodes = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Core GPU device nodes bound when gpu is enabled.";
              };
              gpu_ro_paths = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Read-only driver and sysfs GPU paths bound when gpu is enabled.";
              };
              gamepad_dev_nodes = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Input device nodes bound when gamepad is enabled.";
              };
              webcam_sys_path = lib.mkOption {
                type = lib.types.str;
                default = "";
                description = "Sysfs class directory scanned for webcam nodes.";
              };
              portal_etc_paths = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Host /etc paths bound into portal usr-fd containers.";
              };
              extra_runtime_ro_binds = lib.mkOption {
                type = lib.types.listOf lib.types.str;
                default = [ ];
                description = "Subpaths under XDG_RUNTIME_DIR mounted read-only if present.";
              };
            };
          };
          default = { };
          description = "Base host paths and expansion rules.";
        };
        pasta_args = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          description = "Arguments passed to pasta in sandboxed network mode.";
        };
        pasta_dns = lib.mkOption {
          type = lib.types.str;
          default = "";
          description = "Nameserver IP written to sandboxed /etc/resolv.conf in pasta mode.";
        };
        singbox_bridge = lib.mkOption {
          type = lib.types.str;
          default = "";
          description = "Local TCP bridge address spec forwarded by sb-executor in singbox mode.";
        };
        singbox_config = lib.mkOption {
          type = lib.types.str;
          default = "$XDG_DATA_HOME/sb-run/sing-box.json";
          description = "Default sing-box configuration file path.";
        };
        syscalls_file = lib.mkOption {
          type = lib.types.str;
          default = "$XDG_DATA_HOME/sb-run/syscalls.json";
          description = "Path to the syscall number table JSON.";
        };
        wayland_protocols_file = lib.mkOption {
          type = lib.types.str;
          default = "$XDG_DATA_HOME/sb-run/wayland-protocols.json";
          description = "Path to the Wayland protocol wire-signature table JSON.";
        };
        fhs_env = lib.mkOption {
          type = lib.types.nullOr lib.types.path;
          default = null;
          description = "Optional buildFHSEnv spec JSON path for host-side FHS mounting without inner userns.";
        };
      };

      config = lib.mkMerge [
        (lib.mkIf config.portals {
          env = {
            PATH = lib.mkDefault "${portal-xdg-open}/bin:\${PATH:-/run/current-system/sw/bin:/bin:/usr/bin}";
            XDG_DATA_DIRS = lib.mkDefault "${portal-files}:\${XDG_DATA_DIRS:-/usr/share:/run/current-system/sw/share}";
            XDG_CONFIG_DIRS = lib.mkDefault "${portal-files}:\${XDG_CONFIG_DIRS:-/etc/xdg}";
          };
        })
        (lib.mkIf config.flatpak_portal {
          dbus.talks = [ "org.freedesktop.portal.Flatpak" ];
        })
      ];
    };

  baseSandboxConfig = {
    singbox_config = "${config.xdg.dataHome}/sb-run/sing-box.json";
    syscalls_file = "${config.xdg.dataHome}/sb-run/syscalls.json";
    wayland_protocols_file = "${config.xdg.dataHome}/sb-run/wayland-protocols.json";
    bins = {
      bwrap = "${staticBwrap}/bin/bwrap";
      sb_executor = "/run/current-system/sw/bin/sb-executor";
      dbus_proxy = "${staticDbusProxy}/bin/xdg-dbus-proxy";
      pasta = "${pasta-pkg}/bin/pasta";
      xwayland_satellite = "${pkgs.xwayland-satellite}/bin/xwayland-satellite";
      singbox = "${sing-box-lite}/bin/sing-box";
      rust_bridge = "/run/current-system/sw/bin/rust-bridge";
      app2unit = "app2unit";
      systemctl = "${pkgs.systemd}/bin/systemctl";
      vpnify = "/run/wrappers/bin/vpnify";
      notify_send = "${pkgs.libnotify}/bin/notify-send";
      gdbus = "${pkgs.glib.bin}/bin/gdbus";
      neovide = "neovide";
      pw_v4l2 = "${pw-portal-shim-pkg}/bin/pw-portal-v4l2";
    };

    seccomp =
      let
        commonAllow = [
          "exit"
          "exit_group"
          "fork"
          "vfork"
          "clone:arg0!&0x7e020080"
          "execve"
          "execveat"
          "wait4"
          "waitid"
          "getpid"
          "getppid"
          "gettid"
          "getpgid"
          "getpgrp"
          "setpgid"
          "getsid"
          "setsid"
          "getuid"
          "geteuid"
          "getgid"
          "getegid"
          "getresuid"
          "getresgid"
          "getgroups"
          "capget"
          "prctl"
          "arch_prctl"
          "seccomp"
          "landlock_create_ruleset"
          "landlock_add_rule"
          "landlock_restrict_self"
          "lsm_get_self_attr"
          "lsm_list_modules"
          "getrlimit"
          "setrlimit"
          "prlimit64"
          "getrusage"
          "times"
          "uname"
          "sysinfo"
          "umask"
          "getpriority"
          "setpriority"
          "sched_yield"
          "sched_getaffinity"
          "sched_setaffinity"
          "sched_getparam"
          "sched_setparam"
          "sched_getscheduler"
          "sched_setscheduler"
          "sched_getattr"
          "sched_setattr"
          "sched_get_priority_max"
          "sched_get_priority_min"
          "sched_rr_get_interval"
          "ioprio_get"
          "ioprio_set"
          "set_tid_address"
          "set_robust_list"
          "get_robust_list"
          "set_thread_area"
          "get_thread_area"
          "rseq"
          "rseq_slice_yield"
          "pidfd_open"
          "pidfd_send_signal"
          "kcmp:arg2==0"

          # Signals / timers / clocks (read-only)
          "rt_sigaction"
          "rt_sigprocmask"
          "rt_sigreturn"
          "rt_sigpending"
          "rt_sigtimedwait"
          "rt_sigqueueinfo"
          "rt_tgsigqueueinfo"
          "rt_sigsuspend"
          "sigaltstack"
          "restart_syscall"
          "kill"
          "tkill"
          "tgkill"
          "pause"
          "alarm"
          "nanosleep"
          "clock_nanosleep"
          "clock_gettime"
          "clock_getres"
          "gettimeofday"
          "time"
          "getitimer"
          "setitimer"
          "timer_create"
          "timer_delete"
          "timer_getoverrun"
          "timer_gettime"
          "timer_settime"
          "timerfd_create"
          "timerfd_gettime"
          "timerfd_settime"

          # Memory management & futex
          "brk"
          "mmap"
          "munmap"
          "mprotect"
          "mremap"
          "msync"
          "mincore"
          "madvise"
          "mlock"
          "mlock2"
          "munlock"
          "membarrier"
          "memfd_create"
          "mseal"
          "map_shadow_stack"
          "pkey_alloc"
          "pkey_free"
          "pkey_mprotect"
          "futex"
          "futex_wait"
          "futex_wake"
          "futex_requeue"
          "futex_waitv"
          "getcpu"
          "getrandom"

          # Filesystem / FD / I/O
          "read"
          "write"
          "open"
          "openat"
          "openat2"
          "creat"
          "close"
          "close_range"
          "lseek"
          "pread64"
          "pwrite64"
          "readv"
          "writev"
          "preadv"
          "pwritev"
          "preadv2"
          "pwritev2"
          "readahead"
          "stat"
          "fstat"
          "lstat"
          "statx"
          "statfs"
          "fstatfs"
          "access"
          "faccessat"
          "faccessat2"
          "chdir"
          "fchdir"
          "getcwd"
          "getdents"
          "getdents64"
          "readlink"
          "readlinkat"
          "link"
          "linkat"
          "unlink"
          "unlinkat"
          "symlink"
          "symlinkat"
          "rename"
          "renameat"
          "renameat2"
          "mkdir"
          "mkdirat"
          "rmdir"
          "chmod"
          "fchmod"
          "fchmodat"
          "fchmodat2"
          "truncate"
          "ftruncate"
          "fallocate"
          "fadvise64"
          "fsync"
          "fdatasync"
          "sync_file_range"
          "utime"
          "utimes"
          "futimesat"
          "utimensat"
          "dup"
          "dup2"
          "dup3"
          "fcntl"
          "flock"
          "ioctl"
          "getxattr"
          "lgetxattr"
          "fgetxattr"
          "listxattr"
          "llistxattr"
          "flistxattr"
          "copy_file_range"
          "sendfile"
          "splice"
          "tee"

          # Event loops / pipes / IPC
          "pipe"
          "pipe2"
          "poll"
          "ppoll"
          "select"
          "pselect6"
          "epoll_create"
          "epoll_create1"
          "epoll_ctl"
          "epoll_wait"
          "epoll_pwait"
          "epoll_pwait2"
          "eventfd"
          "eventfd2"
          "signalfd"
          "signalfd4"
          "inotify_init"
          "inotify_init1"
          "inotify_add_watch"
          "inotify_rm_watch"
          "shmget"
          "shmat"
          "shmdt"
          "shmctl"
          "semget"
          "semctl"
          "mknodat:arg2_u32&0x1000&&arg2_u32!&0xe000"

          # Networking & sockets
          "socket:arg0==1"
          "socket:arg0==2"
          "socket:arg0==10"
          "socket:arg0==16&&arg2==0"
          "socket:arg0==16&&arg2==15"
          "socketpair:arg0==1"
          "bind"
          "listen"
          "accept4"
          "connect"
          "shutdown"
          "getsockname"
          "getpeername"
          "setsockopt"
          "getsockopt"
          "sendto"
          "sendmsg"
          "sendmmsg"
          "recvfrom"
          "recvmsg"
          "recvmmsg"
        ];
        commonDeny = {
          log = {
            enosys = [ "clone3" ];
            eperm = [
              "clone"
              "unshare"
              "setns"
              "ptrace"
              "io_uring_setup"
              "get_mempolicy"
              "mbind"
              "fremovexattr"
              "sync"
            ];
          };
          notify.eperm = [
            "@10:ioctl:arg1_u32==0x5412"
            "@10:ioctl:arg1_u32==0x541c"
          ];
        };
      in
      {
        arch = {
          x86_64 = {
            allow = commonAllow ++ [
              "newfstatat"
              "semop"
              "semtimedop"
              "accept"
            ];
            deny = commonDeny;
          };
          x86 = {
            allow = commonAllow ++ [
              "waitpid"
              "getuid32"
              "geteuid32"
              "getgid32"
              "getegid32"
              "getresuid32"
              "getresgid32"
              "getgroups32"
              "ugetrlimit"
              "sched_rr_get_interval_time64"
              "rt_sigtimedwait_time64"
              "sigaction"
              "signal"
              "sigpending"
              "sigprocmask"
              "sigreturn"
              "sigsuspend"
              "clock_nanosleep_time64"
              "clock_gettime64"
              "clock_getres_time64"
              "timer_gettime64"
              "timer_settime64"
              "timerfd_gettime64"
              "timerfd_settime64"
              "mmap2"
              "futex_time64"
              "_llseek"
              "stat64"
              "fstat64"
              "lstat64"
              "fstatat64"
              "statfs64"
              "fstatfs64"
              "truncate64"
              "ftruncate64"
              "fadvise64_64"
              "utimensat_time64"
              "fcntl64"
              "sendfile64"
              "ppoll_time64"
              "_newselect"
              "pselect6_time64"
              "semtimedop_time64"
              "socketcall"
              "recvmmsg_time64"
            ];
            deny = commonDeny;
          };
        };
      };

    dbus = {
      talks = [
        "org.freedesktop.portal.Desktop"
        "org.freedesktop.portal.Documents"
        "org.freedesktop.portal.Secret"
        "org.freedesktop.portal.Camera"
        "org.freedesktop.Notifications"
        "org.freedesktop.FileManager1"
        "org.freedesktop.ScreenSaver"
        "org.gnome.Mutter.IdleMonitor"
        "org.kde.StatusNotifierWatcher"
        "org.ayatana.indicator.application"
        "com.canonical.AppMenu.Registrar"
        "org.mpris.MediaPlayer2.Player"
      ];
      owns = [
        "org.kde.StatusNotifierItem.*"
        "org.kde.StatusNotifierItem"
        "org.mpris.MediaPlayer2.*"
      ];
    };

    pasta_dns = "192.168.1.1";
    singbox_bridge = "127.0.0.1:[1919,2121]";
    pasta_args = [
      "--config-net"
      "--no-dhcp"
      "--no-dhcpv6"
      "--no-ra"
      "--no-map-gw"
      "-t"
      "none"
      "-u"
      "none"
      "-T"
      "none"
      "-U"
      "none"
      "--ns-ifname"
      "eth0"
      "--address"
      "192.168.1.100"
      "--netmask"
      "255.255.255.0"
      "--gateway"
      "192.168.1.1"
      "--dns-forward"
      "192.168.1.1"
      "--search"
      "none"
    ];

    paths = {
      ro_system_paths = [
        "/nix/store"
        "/bin"
        "/usr/bin"
        "/run/current-system"
        "/etc/xdg"
        "/etc/alsa"
        "/etc/egl"
        "/etc/nvidia"
        "/etc/fonts"
        "/etc/localtime"
        "/etc/zoneinfo"
        "/etc/profiles"
        "/etc/static"
        "/nix/profile"
        "/nix/var/nix/profiles"
        "/etc/ssl/certs"
        "/etc/static/ssl/certs"
        "/etc/pki"
        "/etc/hosts"
        "/etc/nsswitch.conf"
        "/etc/machine-id"
        "/etc/os-release"
        "/etc/mime.types"
        "/etc/passwd"
        "/etc/group"
        "/sys/class/hwmon"
        "/etc/xdg/openxr"
      ];
      user_theme_subpaths = [
        ".nix-profile"
        ".local/state/nix/profile"
        ".icons"
        ".themes"
        ".fonts"
      ];
      xdg_config_subpaths = [
        "user-dirs.dirs"
        "user-dirs.conf"
        "fontconfig"
        "gtk-4.0"
        "gtk-3.0"
        "qt6ct"
        "qt5ct"
        "Kvantum"
        "starship.toml"
        "fastfetch"
        "openvr"
        "openxr"
      ];
      xdg_data_subpaths = [
        "zsh/.zshenv"
        "zsh/.zshrc"
        "icons"
        "themes"
        "color-schemes"
        "fonts"
      ];
      nvidia_nodes = [
        "/dev/nvidia0"
        "/dev/nvidiactl"
        "/dev/nvidia-modeset"
        "/dev/nvidia-uvm"
        "/dev/nvidia-uvm-tools"
      ];
      gpu_dev_nodes = [ "/dev/dri" ];
      gpu_ro_paths = [
        "/run/opengl-driver"
        "/run/opengl-driver-32"
        "/sys/dev/char"
        "/sys/devices/pci0000:00"
        "/sys/class/drm"
        "/sys/devices"
        "/sys/bus/pci"
      ];
      gamepad_dev_nodes = [
        "/dev/input"
      ];
      webcam_sys_path = "/sys/class/video4linux";
      portal_etc_paths = [
        "/etc/passwd"
        "/etc/group"
        "/etc/hosts"
        "/etc/resolv.conf"
        "/etc/machine-id"
        "/etc/os-release"
        "/etc/localtime"
        "/etc/zoneinfo"
        "/etc/ssl/certs"
        "/etc/static/ssl/certs"
        "/etc/pki"
        "/etc/fonts"
      ];
      extra_runtime_ro_binds = [ "wivrn" ];
    };
  };

  evalSandboxConfig =
    extraModules:
    removeAttrs
      (lib.evalModules {
        modules = [
          sandboxConfigModule
          baseSandboxConfig
        ]
        ++ extraModules;
      }).config
      [ "_module" ];

  mkFhsEnvSpec =
    fhsPkg:
    pkgs.runCommandLocal "${fhsPkg.name or "fhs"}-spec.json"
      {
        nativeBuildInputs = [ pkgs.python3 ];
        passAsFile = [ "script" ];
        script = ''
          import json, os, re, sys

          fhs_pkg, out_path, rootfs = sys.argv[1], sys.argv[2], sys.argv[3]
          glibc_dirs = [d for d in sys.argv[4].split(":") if d]

          bin_dir = os.path.join(fhs_pkg, "bin")
          bwrap_scripts = []
          script_text = ""
          for entry in sorted(os.listdir(bin_dir)):
              target = os.path.realpath(os.path.join(bin_dir, entry))
              if target.endswith("-bwrap") and os.path.isfile(target):
                  bwrap_scripts.append(target)
                  if not script_text:
                      with open(target, "r", encoding="utf-8") as fh:
                          script_text = fh.read()

          if not script_text:
              raise RuntimeError(f"No *-bwrap script found in {bin_dir}")

          m_init = re.search(r"--symlink\s+(/nix/store/\S+-init)\s+/init", script_text)
          m_cinit = re.search(r"(/nix/store/\S+-container-init)\b", script_text)
          if not m_init or not m_cinit:
              raise RuntimeError(f"Unable to extract init paths from {bwrap_scripts[0]}")

          m_etc = re.search(r"for i in (/etc/\S+(?:\s+/etc/\S+)*);\s*do", script_text)
          etc_binds = m_etc.group(1).split() if m_etc else []

          spec = {
              "rootfs": rootfs,
              "container_init": m_cinit.group(1),
              "real_init": m_init.group(1),
              "bwrap_scripts": sorted(set(bwrap_scripts)),
              "glibc_dirs": glibc_dirs,
              "etc_binds": etc_binds,
              "ld_so_conf": "\n".join([
                  "/lib",
                  "/lib/x86_64-linux-gnu",
                  "/lib64",
                  "/usr/lib",
                  "/usr/lib/x86_64-linux-gnu",
                  "/usr/lib64",
                  "/lib/i386-linux-gnu",
                  "/lib32",
                  "/usr/lib/i386-linux-gnu",
                  "/usr/lib32",
                  "/run/opengl-driver/lib",
                  "/run/opengl-driver-32/lib",
              ]) + "\n",
              "zoneinfo": "/etc/zoneinfo" in script_text and "/usr/share/zoneinfo" in script_text,
          }
          with open(out_path, "w", encoding="utf-8") as fh:
              json.dump(spec, fh)
        '';
      }
      ''
        python3 "$scriptPath" "${fhsPkg}" "$out" "${fhsPkg.fhsenv}" \
          "${pkgs.glibc}${
            lib.optionalString (fhsPkg.fhsenv.isMultiBuild or false) ":${pkgs.pkgsi686Linux.glibc}"
          }"
      '';

  sbRunConfigFile = (pkgs.formats.json { }).generate "sb-run-config.json" (evalSandboxConfig [ ]);

  wrapProxyHelper = pkgs.writers.writePython3 "sb-wrap-proxy" { } ''
    import os
    import re
    import shlex
    import sys

    out, pkg, wrapper_path, app_id, main_desktop_file = sys.argv[1:6]

    with open(wrapper_path, "r", encoding="utf-8") as fh:
        shebang, wrapper_body = fh.read().split("\n", 1)

    exes = []
    metas = []
    seen_dirs = set()

    for dirpath, dirnames, filenames in os.walk(out, followlinks=True):
        try:
            st = os.stat(dirpath)
        except OSError:
            dirnames[:] = []
            continue
        key = (st.st_dev, st.st_ino)
        if key in seen_dirs:
            dirnames[:] = []
            continue
        seen_dirs.add(key)

        for fn in sorted(filenames):
            full = os.path.join(dirpath, fn)
            if not os.path.exists(full):
                continue
            rel = os.path.relpath(full, out)
            real_target = os.path.realpath(full)
            if fn.endswith((".desktop", ".service")):
                metas.append((rel, real_target))
            elif not (fn.endswith((".so", ".node")) or ".so." in fn):
                if os.access(real_target, os.X_OK):
                    try:
                        with open(real_target, "rb") as f:
                            hdr = f.read(4)
                    except OSError:
                        continue
                    if hdr == b"\x7fELF" or hdr[:2] == b"#!":
                        exes.append((rel, real_target))


    def materialize_dir(rel_dir):
        if not rel_dir or rel_dir == ".":
            return
        cur = out
        for part in rel_dir.split(os.sep):
            if not part or part == ".":
                continue
            cur = os.path.join(cur, part)
            if os.path.islink(cur) and os.path.isdir(cur):
                target = os.path.realpath(cur)
                os.unlink(cur)
                os.makedirs(cur, mode=0o755)
                for entry in os.listdir(target):
                    src_entry = os.path.join(target, entry)
                    os.symlink(src_entry, os.path.join(cur, entry))
            elif os.path.isdir(cur):
                os.chmod(cur, 0o755)


    wrapped_rels = {rel for rel, _ in exes}
    for rel, real_target in exes:
        materialize_dir(os.path.dirname(rel))
        dst = os.path.join(out, rel)
        if os.path.islink(dst) or os.path.exists(dst):
            os.unlink(dst)
        target_line = f"TARGET={shlex.quote(real_target)}"
        with open(dst, "w", encoding="utf-8") as fh:
            fh.write(f"{shebang}\n{target_line}\n{wrapper_body}")
        os.chmod(dst, 0o755)

    store_path_re = re.compile(r'(/nix/store/[^/\s"\';]+/)([^\s"\';]+)')
    token_re = re.compile(r'"[^"]*"|\'[^\']*\'|\S+')
    exec_line_re = re.compile(r'^(\s*(?:Exec|TryExec|ExecStart)\s*=)(.*)$')


    def rewrite_store_ref(m):
        rel = m.group(2)
        candidate = os.path.join(out, rel)
        if os.path.exists(candidate):
            return candidate
        bin_rel = os.path.join("bin", os.path.basename(rel))
        if bin_rel in wrapped_rels:
            return os.path.join(out, bin_rel)
        return m.group(0)


    def rewrite_exec_value(val, allow_env_skip):
        val = store_path_re.sub(rewrite_store_ref, val)
        matches = list(token_re.finditer(val))
        idx = 0
        if allow_env_skip and matches:
            first = matches[0].group(0).strip("\"'")
            if first == "env" or first.endswith("/bin/env"):
                idx = 1
                while idx < len(matches):
                    tok = matches[idx].group(0).strip("\"'")
                    if "=" in tok and not tok.startswith("-"):
                        idx += 1
                    else:
                        break
        if idx < len(matches):
            m = matches[idx]
            tok = m.group(0).strip("\"'")
            if "/" not in tok:
                bin_rel = os.path.join("bin", tok)
                if bin_rel in wrapped_rels:
                    repl = os.path.join(out, bin_rel)
                    val = val[:m.start()] + repl + val[m.end():]
        return val


    for rel, real_target in metas:
        materialize_dir(os.path.dirname(rel))
        dst = os.path.join(out, rel)
        if os.path.islink(dst) or os.path.exists(dst):
            os.unlink(dst)
        with open(real_target, "r", encoding="utf-8", errors="replace") as fh:
            text = fh.read().replace(pkg, out)

        new_lines = []
        for line in text.splitlines(keepends=True):
            eol = ""
            if line.endswith("\r\n"):
                body, eol = line[:-2], "\r\n"
            elif line.endswith("\n"):
                body, eol = line[:-1], "\n"
            else:
                body = line
            m = exec_line_re.match(body)
            if m:
                prefix, val = m.group(1), m.group(2)
                is_exec = prefix.strip().startswith(("Exec=", "Exec "))
                val = rewrite_exec_value(val, allow_env_skip=is_exec)
                line = f"{prefix}{val}{eol}"
            new_lines.append(line)

        with open(dst, "w", encoding="utf-8") as fh:
            fh.writelines(new_lines)
        os.chmod(dst, 0o644)

    apps_dir = os.path.join(out, "share", "applications")
    if os.path.isdir(apps_dir):
        materialize_dir(os.path.join("share", "applications"))
        apps = sorted(
            os.path.join(apps_dir, fn)
            for fn in os.listdir(apps_dir)
            if fn.endswith(".desktop")
        )
        target_name = os.path.join(apps_dir, f"{app_id}.desktop")
        if main_desktop_file != "none":
            src = os.path.join(apps_dir, main_desktop_file)
            if os.path.exists(src) and src != target_name:
                os.rename(src, target_name)
        elif len(apps) == 1 and apps[0] != target_name:
            os.rename(apps[0], target_name)
  '';

  mkSandbox =
    args@{
      appId,
      package,
      main_desktop_file ? "none",
      additional_outside_commands ? "",
      additional_inside_commands ? "",
      extraAttrs ? [ ],
      ...
    }:
    let
      autoFhsPkg =
        if args ? fhs_env then
          args.fhs_env
        else if package ? fhsenv then
          package
        else
          null;
      resolvedFhsSpec =
        if autoFhsPkg == null then
          null
        else if lib.isDerivation autoFhsPkg && autoFhsPkg ? fhsenv then
          mkFhsEnvSpec autoFhsPkg
        else
          autoFhsPkg;

      sandboxModuleArgs =
        (removeAttrs args [
          "appId"
          "package"
          "main_desktop_file"
          "additional_outside_commands"
          "additional_inside_commands"
          "extraAttrs"
          "fhs_env"
        ])
        // lib.optionalAttrs (resolvedFhsSpec != null) { fhs_env = resolvedFhsSpec; };

      evaluatedConfig = evalSandboxConfig [ sandboxModuleArgs ];
      appConfigJson = (pkgs.formats.json { }).generate "sb-run-${appId}.json" evaluatedConfig;

      wrapperScript = pkgs.writeShellScript "sandbox-launcher-${appId}" ''
        if [ ! -e "/.sb-sandbox" ] && [ -z "''${SB_SANDBOX:-}" ]; then
          MY_CGROUP="/sys/fs/cgroup$(cat /proc/self/cgroup | cut -d: -f3)"
          MY_SCOPE="$(basename "$MY_CGROUP" 2>/dev/null)"
          case "$MY_SCOPE" in
            *"${appId}"*)
              ;;
            *)
              exec app2unit -a "${appId}" -- "$0" "$@"
              ;;
          esac

          mkdir -p "$MY_CGROUP/helpers"
          echo $$ > "$MY_CGROUP/helpers/cgroup.procs"
          echo "+memory +pids +cpu +io" > "$(dirname "$MY_CGROUP")/cgroup.subtree_control" 2>/dev/null || true
          echo "+memory +pids +cpu +io" > "$MY_CGROUP/cgroup.subtree_control" 2>/dev/null || true
          mkdir -p "$MY_CGROUP/inside"
          export MY_CGROUP MY_SCOPE

          export START_TIME=$(date +%s%N)
          export APP_ID="${appId}"

          export SANDBOX_DIR="$XDG_RUNTIME_DIR/.nixpak/${appId}"
          export SANDBOXED_RUNTIME_DIR="$SANDBOX_DIR/runtime"
          mkdir -p "$SANDBOXED_RUNTIME_DIR"

          ${additional_outside_commands}
          exec sb-run --config ${appConfigJson} --id ${lib.escapeShellArg appId} \
            ${
              lib.optionalString (
                additional_inside_commands != ""
              ) "--inside-init ${lib.escapeShellArg additional_inside_commands}"
            } \
            -- "$TARGET" "$@"
        else
          exec "$TARGET" "$@"
        fi
      '';

      wrapWithProxy =
        pkg:
        let
          wrapped =
            pkgs.symlinkJoin {
              name = "${appId}-wrapper";
              paths = [ pkg ];
              postBuild = ''
                ${wrapProxyHelper} "$out" "${pkg}" "${wrapperScript}" ${lib.escapeShellArg appId} ${lib.escapeShellArg main_desktop_file}
              '';
            }
            // {
              pname = "${appId}-wrapped";
              version = pkg.version or "1.0";
            };
        in
        wrapped
        // (lib.optionalAttrs (pkg ? override) {
          override = overrideArgs: wrapWithProxy (pkg.override overrideArgs);
        })
        // (lib.optionalAttrs (pkg ? overrideAttrs) {
          overrideAttrs = f: wrapWithProxy (pkg.overrideAttrs f);
        });

      mainWrapper = wrapWithProxy package;
      proxiedExtra = lib.genAttrs extraAttrs (
        attr:
        let
          origAttr = package.${attr} or null;
        in
        if lib.isDerivation origAttr then wrapWithProxy origAttr else origAttr
      );
    in
    mainWrapper
    // proxiedExtra
    // (lib.optionalAttrs (package ? override) {
      override =
        overrideArgs:
        mkSandbox (
          args
          // {
            package = package.override overrideArgs;
          }
        );
    })
    // (lib.optionalAttrs (package ? overrideAttrs) {
      overrideAttrs =
        f:
        mkSandbox (
          args
          // {
            package = package.overrideAttrs f;
          }
        );
    });

  cfg = config.sandboxing;
in
{
  options.sandboxing = {
    enable = lib.mkEnableOption "app sandboxing";
    seccomp = {
      action = lib.mkOption {
        type = seccompActionType;
        default = "eperm";
        description = "Global default seccomp action for blocked syscalls (eperm, enosys, eacces, einval, enotsup, kill, trap).";
      };
      notify = lib.mkOption {
        type = seccompNotifyType;
        default = "notify";
        description = "Global default seccomp reporting mode for blocked syscalls (none, log, notify, notify_log).";
      };
      notify_settings = lib.mkOption {
        type = mkNotifySettingsType {
          urgency = "critical";
          timeout_ms = 0;
          sound = true;
        };
        default = { };
        description = "Global default notification settings for seccomp alerts.";
      };
      fields = lib.mkOption {
        type = mkSeccompFieldsType (lib.mapAttrs (_: _: true) seccompFieldDescriptions);
        default = { };
        description = "Global default fields included in seccomp logs and desktop notifications.";
      };
    };
    wayland = {
      clipboard_filter = lib.mkOption {
        type = mkClipboardFilterType {
          enable = true;
          notify = {
            enable = true;
            urgency = "low";
            timeout_ms = 2000;
            sound = false;
            external = true;
            blocked = true;
            portal = false;
            key_combo = false;
            self = false;
          };
          self = {
            enable = true;
            portal = {
              enable = true;
              timeout_ms = 5000;
            };
            key_combo = {
              enable = true;
              combos = [ "Ctrl + V" ];
              timeout_ms = 5000;
            };
          };
        };
        default = { };
        description = "Global default Wayland clipboard and primary-selection filtering configuration.";
      };
    };
  };

  config = lib.mkMerge [
    {
      _module.args = {
        inherit
          staticBwrap
          mkSandbox
          mkFhsEnvSpec
          zypakPkg
          ;
      };
    }
    (lib.mkIf cfg.enable {
      home.packages = [
        staticBwrap
        pasta-pkg
        pw-portal-shim-pkg
      ];
      xdg.dataFile = {
        "sb-run/config.json".source = sbRunConfigFile;
        "sb-run/syscalls.json".source = syscallsJson;
        "sb-run/wayland-protocols.json".source = waylandProtocolsJson;
        "sb-run/sing-box.json".source = sing-box-sandbox-config;
      };
    })
  ];
}
