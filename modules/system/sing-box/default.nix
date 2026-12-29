{
  config,
  lib,
  pkgs,
  inputs,
  evalAndSubstitute,
  ...
}:
with lib;
let
  cfg = config.sing-box;
  dns = "1.1.1.1";
  dns-ipv6 = "2606:4700:4700::1111";
  dns-tls-name = "cloudflare-dns.com";
  zapret-qnum = "210";
  MTU = 1480;
  CREDENTIAL_DIR = "/etc/credstore";
  CACHE_DIR = "/var/lib/private/sing-box";
  zapret-flags = evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/zapret-flags;
    scope = { inherit pkgs inputs; };
  };

  processes = [
    "Battle.net.exe"
    ".AyuGram-wrapped"
    ".Discord-wrapped"
    ".spotify-wrapped"
    "TeamSpeak"
    "electron"
    "prismlauncher"
  ];

  build-config-py = pkgs.writers.writePython3 "build-config.py" { } (
    builtins.readFile ../../../stuff/system/sing-box/build-config.py
  );

  xray-to-singbox = pkgs.writers.writePython3Bin "xray-to-singbox" {
    flakeIgnore = [
      "E501"
      "W503"
    ];
  } (builtins.readFile ../../../stuff/system/sing-box/xray-to-singbox.py);

  patched-sing-box =
    let
      src = inputs.sing-box-extended;
      version = builtins.head (
        builtins.match "^([0-9]+\\.[0-9]+\\.[0-9]+).*" (
          builtins.elemAt (builtins.split "\n#### " (builtins.readFile "${src}/docs/changelog.md")) 2
        )
      );
    in
    pkgs.buildGoModule {
      pname = "sing-box-extended";
      inherit version src;
      patches = [ ../../../stuff/patches/sing-box.patch ];
      vendorHash = "sha256-PptONnmjIPClux5XEuvmB+xzJPTJwZhGJEByZfzTeWM=";
      overrideModAttrs = _: {
        name = "sing-box-extended-go-modules-${
          builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.mod")
        }-${builtins.substring 0 12 (builtins.hashFile "sha256" "${src}/go.sum")}";
      };
      subPackages = [ "cmd/sing-box" ];
      env.CGO_ENABLED = 0;
      tags = [
        "with_gvisor"
        "with_quic"
        "with_dhcp"
        "with_wireguard"
        "with_utls"
        "with_acme"
        "with_clash_api"
        "with_tailscale"
        "with_masque"
        "with_mtproxy"
        "with_ccm"
        "with_ocm"
        "with_trusttunnel"
        "with_call"
        "with_sudoku"
        "with_cloudflared"
        "with_usbip"
        "with_openvpn"
        "with_openconnect"
        "badlinkname"
        "tfogo_checklinkname0"
      ];
      ldflags = [
        "-s"
        "-w"
        "-X=github.com/sagernet/sing-box/constant.Version=${version}"
        "-X=runtime.godebugDefault=multipathtcp=0,tlssha1=1"
        "-checklinkname=0"
      ];
      doCheck = false;
    };

  sharedDnsServers = [
    {
      tag = "dns-v6-dot";
      type = "tls";
      server = dns-ipv6;
      server_port = 853;
      tls = {
        enabled = true;
        server_name = dns-tls-name;
      };
    }
    {
      tag = "dns-v4-dot";
      type = "tls";
      server = dns;
      server_port = 853;
      tls = {
        enabled = true;
        server_name = dns-tls-name;
      };
    }
    {
      tag = "dns-doh";
      type = "https";
      server = dns;
      server_port = 443;
      tls = {
        enabled = true;
        server_name = dns-tls-name;
      };
    }
  ];

  # Shared sing-box config (upstream/SFA-compatible; no routing logic, domains, process rules, or host bridges)
  sing-box-shared-config = {
    log.level = "info";

    inbounds = [
      {
        type = "tun";
        interface_name = "tun0";
        mtu = MTU;
        strict_route = true;
        auto_route = true;
        auto_redirect = true;
        address = [
          "172.19.0.1/30"
          "fd00::1/126"
        ];
      }
    ];

    route = {
      auto_detect_interface = true;
      final = "proxy";
      default_domain_resolver = "dns-local";
      rules = [
        { action = "sniff"; }
        {
          protocol = "dns";
          action = "hijack-dns";
        }
      ];
    };

    dns = {
      cache_capacity = 10000;
      final = "dns-v6-dot";
      servers = (map (s: s // { detour = "proxy"; }) sharedDnsServers) ++ [
        {
          tag = "dns-local";
          type = "local";
        }
      ];
      rules = [
        # Happy Eyeballs: параллельная гонка (DoT IPv6, DoT IPv4 и DoH 443)
        {
          action = "evaluate";
          server = "dns-v6-dot";
          tag = "v6-dot";
        }
        {
          action = "evaluate";
          server = "dns-v4-dot";
          tag = "v4-dot";
        }
        {
          action = "evaluate";
          server = "dns-doh";
          tag = "doh";
        }
        {
          action = "respond";
          match_response = "v6-dot";
          race = true;
        }
        {
          action = "respond";
          match_response = "v4-dot";
          race = true;
        }
        {
          action = "respond";
          match_response = "doh";
          race = true;
        }
      ];
    };

    outbounds = [
      {
        tag = "proxy";
        type = "selector";
        outbounds = [ "direct" ];
      }
      {
        tag = "direct";
        type = "direct";
      }
    ];
  };

  # Host-only overlay merged with sing-box-shared-config in Nix
  sing-box-host-config = {
    experimental = {
      clash_api.external_controller = "127.0.0.1:9090";
      cache_file = {
        enabled = true;
        path = "/var/lib/sing-box-daemon/cache.db";
      };
    };

    inbounds = [
      {
        type = "mixed";
        tag = "mixed-in";
        listen = "127.0.0.1";
        listen_port = 2080;
      }
      {
        type = "direct";
        tag = "dns-in";
        listen = "127.0.0.1";
        listen_port = 53;
      }
      {
        type = "vless";
        tag = "direct-in";
        listen = "127.0.0.1";
        listen_port = 2121;
        users = [
          {
            uuid = "a1c0d4be-6c12-485c-8515-4451ee91ddc3";
            name = "sandbox-user";
          }
        ];
      }
      {
        type = "vless";
        tag = "vless-in";
        listen = "127.0.0.1";
        listen_port = 1919;
        users = [
          {
            uuid = "a1c0d4be-6c12-485c-8515-4451ee91ddc3";
            name = "sandbox-user";
          }
        ];
      }
    ]
    ++ sing-box-shared-config.inbounds;

    route = sing-box-shared-config.route // {
      final = "final-toggle";
      default_domain_resolver = "dns-v6-dot";
      rule_set = [
        {
          tag = "zen-rules";
          type = "inline";
          rules = [
            {
              process_name = [
                "zen"
                ".zen-wrapped"
                "zen-bin"
                "zen.bin"
                ".zen-twilight-wrapped"
                "zen-twilight"
                ".zen-twilight-wrapper"
                "zen-twilight"
              ];
            }
          ];
        }
        {
          tag = "proxy-rules";
          type = "inline";
          rules = [
            {
              source_ip_cidr = [
                "10.200.0.0/24"
                "fd00:200::/126"
              ];
            }
            {
              domain_suffix = [
                "dis.gd"
                "discord.co"
                "discord.com"
                "discord.design"
                "discord.dev"
                "discord.gg"
                "discord.gift"
                "discord.gifts"
                "discord.media"
                "discord.new"
                "discord.store"
                "discord.tools"
                "discordapp.com"
                "discordapp.net"
                "discordmerch.com"
                "discordpartygames.com"
                "discord-activities.com"
                "discordactivities.com"
                "discordsays.com"
                "discordstatus.com"
                "googlevideo.com"
                "youtu.be"
                "youtube.com"
                "ytimg.com"
                "ggpht.com"
                "animego.org"
                "animego.one"
                "animego.bz"
                "aniboom.one"
                "ya-ligh.com"
                "jut.su"
                "aistudio.google.com"
                "chatgpt.com"
                "ai.google.dev"
                "generativelanguage.googleapis.com"
                "content-generativelanguage.googleapis.com"
                "makersuite.google.com"
                "clients6.google.com"
                "cachix.org"
                "garnix.io"
                "gemini.google.com"
                "s3.dualstack.us-east-2.amazonaws.com"
                "beatsaver.com"
                "sagernet.com"
                "cloudflare-ech.com"
                "aiplatform.googleapis.com"
                "oauth2.googleapis.com"
                "apis.google.com"
                "googleapis.com"
                "cloudfront.net"
                "flakehub.com"
                "votv.dev"
                "itch.io"
                "itch.zone"
                "spotify.com"
                "quora.com"
                "geekbench.com"
                "website-files.com"
                "localizeapi.com"
                "steamcmd.net"
                "tonelib.vip"
                "exa.ai"
                "rutracker.org"
                "rutracker.cc"
                "bitwarden.com"
                "klipy.com"
              ];
            }
            { process_name = processes; }
            {
              inbound = [
                "vless-in"
                "mixed-in"
              ];
            }
          ];
        }
      ];

      rules = [
        { action = "sniff"; }
        {
          inbound = [
            "dns-in"
            "direct-in"
          ];
          port = 53;
          action = "hijack-dns";
        }
        {
          ip_cidr = [
            "192.168.0.0/16"
            "10.200.0.0/24"
            "fd00:200::/126"
            "${dns}/32"
            "${dns-ipv6}/128"
          ];
          outbound = "direct";
        }
        {
          source_ip_cidr = [
            "10.200.0.0/24"
            "fd00:200::/126"
          ];
          network = "icmp";
          outbound = "direct";
        }
        {
          type = "logical";
          mode = "or";
          rules = [
            {
              ip_version = 6;
              outbound_selected.proxy = ".*block-v6.*";
              rule_set = "proxy-rules";
            }
            {
              ip_version = 6;
              outbound_selected.zen-toggle = ".*block-v6.*";
              rule_set = "zen-rules";
            }
          ];
          action = "reject";
        }
        {
          type = "logical";
          mode = "or";
          action = "reject";
          rules = [
            {
              port = 443;
              network = "udp";
              outbound_selected.proxy = ".*block-quic.*";
              rule_set = "proxy-rules";
            }
            {
              port = 443;
              network = "udp";
              outbound_selected.zen-toggle = ".*block-quic.*";
              rule_set = "zen-rules";
            }
          ];
        }
        {
          rule_set = "proxy-rules";
          outbound = "proxy";
        }
        {
          rule_set = "zen-rules";
          outbound = "zen-toggle";
        }
      ];
    };

    dns = sing-box-shared-config.dns // {
      neg_ttl = 1;
      servers = sharedDnsServers;
      rules = [
        {
          type = "logical";
          mode = "or";
          action = "reject";
          rules = [
            {
              query_type = [ "AAAA" ];
              outbound_selected.proxy = ".*block-v6.*";
              rule_set = "proxy-rules";
            }
            {
              query_type = [ "AAAA" ];
              outbound_selected.zen-toggle = ".*block-v6.*";
              rule_set = "zen-rules";
            }
            {
              query_type = [ "AAAA" ];
              outbound_selected.proxy = ".*block-v6.*";
              inbound = [ "direct-in" ];
            }
          ];
        }
      ]
      ++ sing-box-shared-config.dns.rules;
    };

    outbounds = [
      {
        tag = "zen-toggle";
        type = "selector";
        outbounds = [
          "direct"
          "proxy"
        ];
      }
      {
        tag = "proxy";
        type = "selector";
        outbounds = [
          "direct"
          "zapret"
          "fptn"
        ];
      }
      {
        tag = "final-toggle";
        type = "selector";
        outbounds = [
          "direct"
          "proxy"
        ];
      }
      {
        type = "direct";
        tag = "zapret";
        inet4_bind_address = "10.201.0.1";
        inet6_bind_address = "fd00:201::1";
      }
      {
        tag = "direct";
        type = "direct";
      }
      {
        type = "vless";
        tag = "fptn";
        server = "127.0.0.1";
        server_port = 10808;
        uuid = "a1c0d4be-6c12-485c-8515-4451ee91ddc3";
        packet_encoding = "xudp";
      }
    ];
  };

  sing-box-shared-config-file =
    (pkgs.formats.json { }).generate "sing-box-config-shared"
      sing-box-shared-config;
  sing-box-config-file = (pkgs.formats.json { }).generate "sing-box-config-base" (
    sing-box-shared-config // sing-box-host-config
  );

  vpnifyBin = pkgs.stdenv.mkDerivation {
    pname = "vpnify";
    version = "1.0";
    dontUnpack = true;
    buildPhase = "gcc -O2 -Wall ${../../../stuff/system/sing-box/vpnify.c} -o vpnify";
    installPhase = ''
      mkdir -p $out/bin
      install -m 0755 vpnify $out/bin/vpnify
    '';
  };

  vpnRoutingNft = pkgs.writeText "vpn_routing.nft" (evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/vpn_routing.nft;
    scope = { inherit zapret-qnum; };
  });

  cleanup_script = pkgs.writeShellScript "sing-box-cleanup" (evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/sing-box-cleanup.sh;
    scope = { inherit pkgs; };
  });

  setup_script = pkgs.writeShellScript "sing-box-setup" (evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/sing-box-setup.sh;
    scope = {
      inherit
        pkgs
        cleanup_script
        vpnRoutingNft
        MTU
        ;
    };
  });

  sub-output-path = if cfg.subscription.enable then cfg.subscription.outputPath else "";

  init_script = pkgs.writeShellScript "sing-box-init" (evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/sing-box-init.sh;
    scope = {
      inherit
        pkgs
        setup_script
        CACHE_DIR
        patched-sing-box
        sing-box-config-file
        sub-output-path
        ;
    };
  });

  merge_script = pkgs.writeShellScript "sing-box-merge" (evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/sing-box-merge.sh;
    scope = {
      inherit
        pkgs
        CREDENTIAL_DIR
        CACHE_DIR
        build-config-py
        patched-sing-box
        sing-box-config-file
        sing-box-shared-config-file
        sub-output-path
        ;
    };
  });

  stop_script = pkgs.writeShellScript "sing-box-stop" ''
    ${cleanup_script}
    ${pkgs.systemd}/bin/systemctl start dnsmasq.service 2>/dev/null || true
  '';

  fptnClientCli = import ../../../stuff/system/sing-box/fptn-client-cli.nix { inherit pkgs inputs; };
  fptn-port = 10808;
  fptn-uuid = "a1c0d4be-6c12-485c-8515-4451ee91ddc3";
  fptn-server = cfg.fptn.server;
  fptn-sni = cfg.fptn.sni;
  fptn-bypass-method = cfg.fptn.bypassMethod;
  fptn-bridge = pkgs.writeShellScriptBin "fptn-bridge" (evalAndSubstitute {
    string = builtins.readFile ../../../stuff/system/sing-box/fptn-bridge.sh;
    scope = {
      inherit
        pkgs
        fptnClientCli
        patched-sing-box
        fptn-port
        fptn-uuid
        fptn-server
        fptn-sni
        fptn-bypass-method
        ;
    };
  });

in
{
  options.sing-box = {
    enable = mkEnableOption "sing-box";
    subscription = {
      enable = mkEnableOption "generate SFA subscription config from shared sing-box config during sing-box-init";
      outputPath = mkOption {
        type = types.str;
        default = "/run/sing-box-sub/config.json";
        description = "Path where the generated SFA subscription JSON is written";
      };
    };
    processes_to_proxy = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      internal = true;
      visible = false;
    };
    fptn = {
      enable = mkOption {
        type = types.bool;
        default = true;
        description = "Enable FPTN bridge service";
      };
      server = mkOption {
        type = types.str;
        default = "auto";
        description = "Preferred FPTN server name";
      };
      sni = mkOption {
        type = types.str;
        default = "rutube.ru";
        description = "FPTN TLS SNI disguise domain";
      };
      bypassMethod = mkOption {
        type = types.str;
        default = "obfuscation";
        description = "FPTN censorship bypass method";
      };
    };
  };

  config = mkIf cfg.enable {
    sing-box.processes_to_proxy = processes;
    environment.systemPackages = [ xray-to-singbox ];

    systemd.services = {
      stubby.wantedBy = lib.mkForce [ ];

      dnsmasq = {
        wantedBy = lib.mkForce [ ];
        wants = [ "stubby.service" ];
        after = [ "stubby.service" ];
      };

      sing-box = {
        description = "Sing-box Connection Supervisor and Physical Link Watcher";
        wantedBy = [ "multi-user.target" ];
        after = [ "network-pre.target" ];
        path = with pkgs; [
          systemd
        ];
        serviceConfig = {
          Type = "simple";
          Restart = "always";
          RestartSec = "3s";
          ExecStart = "/run/current-system/sw/bin/sing-box-watcher";
          ExecStopPost = "${pkgs.systemd}/bin/systemctl stop sing-box-init.service";

          NoNewPrivileges = true;
          CapabilityBoundingSet = "";
          ProtectSystem = "strict";
          ProtectHome = true;
          PrivateDevices = true;
          DevicePolicy = "closed";
          PrivateTmp = true;
          PrivateIPC = true;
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
          RestrictAddressFamilies = [
            "AF_UNIX"
            "AF_NETLINK"
          ];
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

      sing-box-init = {
        description = "Sing-box Initialization and Cache Seeder";
        wants = [ "sing-box-core.service" ];
        before = [ "sing-box-core.service" ];
        path = with pkgs; [
          bash
          iproute2
          nftables
          jq
          gnugrep
          gawk
          systemd
          coreutils
        ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          User = "root";
          RuntimeDirectory = "sing-box";
          RuntimeDirectoryMode = "0700";
          ExecStart = "${init_script}";
          ExecStartPost = "${pkgs.systemd}/bin/systemctl start --no-block sing-box-merge.service";
          ExecStop = "${stop_script}";
        };
      };

      sing-box-merge = {
        description = "Sing-box Asynchronous Configuration Merger";
        bindsTo = [ "sing-box-init.service" ];
        after = [
          "sing-box-init.service"
          "sing-box-core.service"
        ];
        path = with pkgs; [
          bash
          jq
          gnugrep
          gawk
          systemd
          python3
          xray-to-singbox
          curl
          cacert
          coreutils
          diffutils
        ];
        serviceConfig = {
          Type = "oneshot";
          User = "root";
          ExecStart = "${merge_script}";
        };
      };

      sing-box-core = {
        description = "Sing-box Core Daemon";
        bindsTo = [ "sing-box-init.service" ];
        conflicts = [ "dnsmasq.service" ];
        after = [
          "sing-box-init.service"
          "dnsmasq.service"
        ];
        unitConfig.OnFailure = [ "dnsmasq.service" ];
        serviceConfig = {
          ExecStart = "${patched-sing-box}/bin/sing-box run -c /run/sing-box/config.json";

          DynamicUser = true;
          RuntimeDirectory = "sing-box-daemon";
          StateDirectory = "sing-box-daemon";
          WorkingDirectory = "/run/sing-box-daemon";
          PrivateDevices = false;
          NoNewPrivileges = true;
          RemoveIPC = true;

          CapabilityBoundingSet = [
            "CAP_NET_ADMIN"
            "CAP_NET_BIND_SERVICE"
            "CAP_NET_RAW"
            "CAP_SYS_PTRACE"
            "CAP_DAC_READ_SEARCH"
          ];
          AmbientCapabilities = [
            "CAP_NET_ADMIN"
            "CAP_NET_BIND_SERVICE"
            "CAP_NET_RAW"
            "CAP_SYS_PTRACE"
            "CAP_DAC_READ_SEARCH"
          ];
          ProtectSystem = "strict";
          ProtectHome = true;
          ProtectControlGroups = true;
          ProtectKernelTunables = false;
          ProtectKernelModules = true;
          ProtectClock = true;
          ProtectKernelLogs = true;
          RestrictNamespaces = false;
          RestrictRealtime = true;
          LockPersonality = true;
          PrivateUsers = false;
          MemoryDenyWriteExecute = true;
          ProtectProc = "default";
          RestrictAddressFamilies = [
            "AF_INET"
            "AF_INET6"
            "AF_NETLINK"
            "AF_UNIX"
          ];
          SystemCallArchitectures = "native";
          SystemCallFilter = "@system-service";
          SystemCallErrorNumber = "EPERM";
          DeviceAllow = "/dev/net/tun rwm";
        };
      };

      zapret = {
        bindsTo = [ "sing-box-core.service" ];
        partOf = [ "sing-box-core.service" ];
        after = [ "sing-box-core.service" ];
        wantedBy = [ "sing-box-core.service" ];
        serviceConfig = {
          DynamicUser = true;
          RuntimeDirectory = "nfqws";
          WorkingDirectory = "/run/nfqws";
          ExecStart = "${pkgs.zapret}/bin/nfqws --qnum=${zapret-qnum} ${zapret-flags}";
          Restart = "always";
          RestartSec = 5;

          PrivateDevices = true;
          NoNewPrivileges = true;
          RemoveIPC = true;

          CapabilityBoundingSet = [
            "CAP_NET_ADMIN"
            "CAP_NET_RAW"
          ];
          AmbientCapabilities = [
            "CAP_NET_ADMIN"
            "CAP_NET_RAW"
          ];
          ProtectSystem = "strict";
          ProtectHome = true;
          ProtectControlGroups = true;
          ProtectKernelTunables = true;
          ProtectKernelModules = true;
          ProtectClock = true;
          ProtectKernelLogs = true;
          RestrictNamespaces = true;
          RestrictRealtime = true;
          LockPersonality = true;
          MemoryDenyWriteExecute = true;
          ProtectProc = "invisible";
          RestrictAddressFamilies = [
            "AF_INET"
            "AF_INET6"
            "AF_NETLINK"
            "AF_UNIX"
          ];
          SystemCallArchitectures = "native";
          SystemCallFilter = "@system-service";
          SystemCallErrorNumber = "EPERM";
        };
      };

      fptn = mkIf cfg.fptn.enable {
        description = "FPTN VPN Bridge for sing-box";
        bindsTo = [ "sing-box-core.service" ];
        partOf = [ "sing-box-core.service" ];
        after = [ "sing-box-core.service" ];
        wantedBy = [ "sing-box-core.service" ];
        serviceConfig = {
          DynamicUser = true;
          RuntimeDirectory = "fptn";
          WorkingDirectory = "/run/fptn";
          EnvironmentFile = "-/etc/credstore/fptn.env";
          ExecStart = "${fptn-bridge}/bin/fptn-bridge";
          Restart = "always";
          RestartSec = 5;

          PrivateDevices = false;
          DeviceAllow = "/dev/net/tun rwm";
          NoNewPrivileges = true;
          RemoveIPC = true;

          CapabilityBoundingSet = [
            "CAP_NET_ADMIN"
            "CAP_NET_RAW"
            "CAP_SYS_ADMIN"
            "CAP_SETUID"
            "CAP_SETGID"
          ];
          AmbientCapabilities = [
            "CAP_NET_ADMIN"
            "CAP_NET_RAW"
            "CAP_SYS_ADMIN"
            "CAP_SETUID"
            "CAP_SETGID"
          ];
          ProtectSystem = true;
          ProtectHome = true;
          ProtectControlGroups = true;
          ProtectKernelTunables = false;
          ProtectKernelModules = true;
          ProtectClock = true;
          ProtectKernelLogs = true;
          RestrictRealtime = true;
          LockPersonality = true;
          ProtectProc = "default";
          RestrictAddressFamilies = [
            "AF_INET"
            "AF_INET6"
            "AF_NETLINK"
            "AF_UNIX"
          ];
          SystemCallArchitectures = "native";
          SystemCallFilter = [
            "@system-service"
            "mount"
            "umount2"
            "pivot_root"
            "chroot"
          ];
          SystemCallErrorNumber = "EPERM";
        };
      };
    };

    security.wrappers.vpnify = {
      owner = "root";
      group = "root";
      capabilities = "cap_sys_admin+ep";
      source = "${vpnifyBin}/bin/vpnify";
    };

    services = {
      stubby = {
        enable = true;
        settings = {
          resolution_type = "GETDNS_RESOLUTION_STUB";
          dns_transport_list = [ "GETDNS_TRANSPORT_TLS" ];
          tls_authentication = "GETDNS_AUTHENTICATION_REQUIRED";
          tls_query_padding_blocksize = 128;
          idle_timeout = 30000;
          listen_addresses = [ "127.0.0.1@8053" ];
          upstream_recursive_servers = [
            {
              address_data = dns-ipv6;
              tls_auth_name = dns-tls-name;
            }
            {
              address_data = dns;
              tls_auth_name = dns-tls-name;
            }
          ];
        };
      };
      dnsmasq = {
        enable = true;
        resolveLocalQueries = false;
        settings = {
          bind-dynamic = true;
          interface = [
            "lo"
            "veth_host"
            "tun-sb"
          ];
          server = [ "127.0.0.1#8053" ];
          neg-ttl = 1;
          cache-size = 10000;
        };
      };
    };

    networking = {
      networkmanager.dns = "none";
      firewall.enable = false;
      nameservers = [
        "127.0.0.1"
      ];
    };
  };
}
