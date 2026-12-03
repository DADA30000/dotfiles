{
  inputs,
  config,
  pkgs,
  lib,
  ...
}:
let
  cfg = config.disks;
  normalUsers = builtins.attrNames (lib.filterAttrs (_: user: user.isNormalUser) config.users.users);
  zfsPackage = pkgs.zfs_unstable;
  zfsAttr = zfsPackage.kernelModuleAttribute;
  zfsMeta = builtins.readFile "${inputs.zfs}/META";
  metaVersion = builtins.head (builtins.match ".*Version:[[:space:]]*([0-9.]+).*" zfsMeta);
  metaMinKernel = builtins.head (builtins.match ".*Linux-Minimum:[[:space:]]*([0-9.]+).*" zfsMeta);
  metaMaxKernel = builtins.head (builtins.match ".*Linux-Maximum:[[:space:]]*([0-9.]+).*" zfsMeta);

  zfsKernelPackages =
    let
      # Filter candidates: matches versioned kernels and testing/rc variants
      zfsCompatibleKernelPackages = lib.filterAttrs (
        name: kernelPackages:
        (builtins.match "linux_([0-9]+_[0-9]+.*|testing.*)" name) != null
        && (builtins.tryEval kernelPackages).success
        && kernelPackages ? ${config.boot.zfs.package.kernelModuleAttribute}
        && (
          let
            kv = lib.versions.majorMinor kernelPackages.kernel.version;
          in
          lib.versionAtLeast kv metaMinKernel && !(lib.versionOlder metaMaxKernel kv)
        )
      ) pkgs.linuxKernel.packages;
    in
    lib.last (
      lib.sort (a: b: (lib.versionOlder a.kernel.version b.kernel.version)) (
        builtins.attrValues zfsCompatibleKernelPackages
      )
    );
  #zfsKernelPackages = pkgs.linuxPackages;
  zfsMajorMinor = "2.4";
  packageZfsMajorMinor = lib.versions.majorMinor config.boot.zfs.package.version;
  zfsOverride = prev: {
    version = "${metaVersion}-${inputs.zfs.shortRev or "unstable"}";
    src = inputs.zfs;
    postPatch =
      builtins.replaceStrings
        [
          "./lib/libshare/os/linux/nfs.c"
          "./lib/libshare/smb.h"
          "substituteInPlace ./module/os/linux/zfs/zfs_ctldir.c"
          "^Linux-Maximum: *${lib.escapeRegex "7.2"}$"
        ]
        [
          "./lib/libzfs/os/linux/libzfs_share_nfs.c"
          "./lib/libzfs/libzfs_share.h"
          "echo Skipping obsolete patch on ./module/os/linux/zfs/zfs_ctldir.c"
          "^Linux-Maximum: *${lib.escapeRegex metaMaxKernel}$"
        ]
        (prev.postPatch or "");
  };
  zfsSched = pkgs.writeShellScript "zfs-sched" ''
    for f in /sys/block/$1/slaves/*/queue/scheduler /sys/block/$1/slaves/*/../queue/scheduler; do
      [ -w "$f" ] && echo none > "$f"
    done
    [ -w "/sys/block/$1/queue/scheduler" ] &&
      ${pkgs.util-linux}/bin/lsblk -no FSTYPE "/dev/$1" | ${pkgs.gnugrep}/bin/grep -qx zfs_member &&
      echo none > "/sys/block/$1/queue/scheduler"
    exit 0
  '';
  commonUserPersistence = {
    files = [ ];
    directories = [
      "Music"
      "Videos"
      "Desktop"
      "Pictures"
      "Projects"
      "Documents"
      "Downloads"
      ".ssh"
      ".umu"
      ".nixpak"
      ".thunderbird"
      ".local/state/rom"
      ".local/state/noctalia"
      ".local/state/wireplumber"
      ".local/share/zsh"
      ".local/share/icons"
      ".local/share/gnupg"
      ".local/share/direnv"
      ".local/share/keyrings"
      ".local/share/containers"
      ".local/share/easyeffects"
      ".local/share/qBittorrent"
      ".local/share/applications"
      ".config/pi"
      ".config/git"
      ".config/zen"
      ".config/flm"
      ".config/wayvr"
      ".config/wivrn"
      ".config/dconf"
      ".config/valent"
      ".config/gtk-3.0"
      ".config/sunshine"
      ".config/easyeffects"
      ".config/qBittorrent"
      ".config/nvim/undodir"
      ".config/net.imput.helium"
      ".cache/nvidia"
      ".cache/mesa_shader_cache"
      ".cache/flake-lock-backups"
      ".cache/radv_builtin_shaders"
    ];
  };
in
{
  options.disks = {
    enable = lib.mkEnableOption "Base disks configuration";
    encryption = lib.mkEnableOption "Enable LUKS encryption for the main drive";
    ssdOptimizations = lib.mkEnableOption "Enable SSD optimizations (TRIM, bypass workqueues, etc.)";
    autoScanZfs = lib.mkEnableOption "Try to scan for zfs drives and mount to /mnt";
  };

  config = lib.mkIf cfg.enable {

    nixpkgs.config.problems.handlers.zfs.broken = "ignore";

    warnings = lib.optional (zfsMajorMinor != packageZfsMajorMinor) ''
      OpenZFS minor version changed from ${zfsMajorMinor} to ${packageZfsMajorMinor} (${config.boot.zfs.package.version}).
      Consider reviewing compatibility flags (e.g. `zpool set compatibility=openzfs-${packageZfsMajorMinor}-linux`) once it has soaked.
    '';

    fileSystems = {
      "/boot".device = lib.mkForce "/dev/disk/by-label/BOOT";
      "/".neededForBoot = true;
      "/nix".neededForBoot = true;
      "/persist".neededForBoot = true;
    };

    hardware.block.scheduler."*" = "bfq";

    environment.persistence."/persist" = {
      enable = true;
      hideMounts = true;
      users = lib.genAttrs (lib.filter (name: name != "guest") normalUsers) (_: commonUserPersistence);
      directories = [
        "/website"
        "/etc/NetworkManager/system-connections"
        "/etc/nixos"
        "/etc/ssh"
        "/etc/lact"
        "/var/log"
        "/var/lib/bluetooth"
        "/var/lib/nixos"
        "/var/lib/systemd"
        "/var/lib/libvirt"
        "/var/lib/sbctl"
        "/var/lib/zerotier-one"
        #"/var/lib/llama-cpp"
        {
          directory = "/var/lib/iwd";
          mode = "u=rwx,g=,o=";
        }
        {
          directory = "/var/lib/private";
          mode = "u=rwx,g=,o=";
        }
        {
          directory = "/etc/credstore";
          mode = "u=rwx,g=,o=";
        }
        {
          directory = "/var/lib/acme";
          user = "acme";
          group = "acme";
          mode = "u=rwx,g=rx,o=rx";
        }
        #{
        #  directory = "/var/lib/suricata";
        #  user = "suricata";
        #  group = "suricata";
        #  mode = "u=rwx,g=rx,o=rx";
        #}
        #{
        #  directory = "/var/lib/cape";
        #  user = "cape";
        #  group = "cape";
        #  mode = "u=rwx,g=,o=";
        #}
        #{
        #  directory = "/var/lib/postgresql";
        #  user = "postgres";
        #  group = "postgres";
        #  mode = "u=rwx,g=rx,o=";
        #}
      ];
      files = [
        "/etc/machine-id"
        "/var/lib/searx-secret"
      ];
    };

    services = {
      zfs.autoScrub.enable = true;
      udev.extraRules =
        lib.optionalString cfg.autoScanZfs ''
          ACTION=="add", SUBSYSTEM=="block", ENV{ID_FS_TYPE}=="crypto_LUKS", RUN+="${pkgs.systemd}/bin/systemctl --no-block restart zfs-automount.service"
          ACTION=="add", SUBSYSTEM=="block", ENV{ID_FS_TYPE}=="zfs_member", RUN+="${pkgs.systemd}/bin/systemctl --no-block restart zfs-automount.service"
        ''
        + ''
          ACTION=="add|change", SUBSYSTEM=="block", KERNEL=="dm-*", ENV{ID_FS_TYPE}=="zfs_member", RUN+="${zfsSched} %k"
          ACTION=="add|change", SUBSYSTEM=="block", ENV{DEVTYPE}=="disk", TEST=="queue/scheduler", RUN+="${zfsSched} %k"
        '';
    };

    systemd.services.zfs-automount = lib.mkIf cfg.autoScanZfs {
      description = "Universal LUKS & ZFS Auto-Mount Engine";
      path = [
        config.boot.zfs.package
        pkgs.util-linux
      ];
      wantedBy = [
        "graphical.target"
        "multi-user.target"
      ];
      after = [
        "local-fs.target"
        "multi-user.target"
        "graphical.target"
      ];
      unitConfig.RequiresMountsFor = "/etc/credstore";

      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "/run/current-system/sw/bin/zfs-automount-all";
      };
    };

    boot = {
      zfs.package = zfsPackage.overrideAttrs zfsOverride;

      kernelPackages = zfsKernelPackages.extend (
        final: prev: {
          ${zfsAttr} = prev.${zfsAttr}.overrideAttrs zfsOverride;
        }
      );

      initrd.systemd.services.zfs-rollback = {
        wantedBy = [ "initrd.target" ];
        after = [ "zfs-import-nixos.service" ];
        before = [ "sysroot.mount" ];
        path = [ config.boot.zfs.package ];
        unitConfig.DefaultDependencies = false;
        description = "Rollback ZFS root and home to blank snapshots";
        serviceConfig = {
          Type = "oneshot";
          ExecStart = "${config.boot.zfs.package}/bin/zfs rollback -r nixos/root@blank";
        };
      };
    };

    disko.devices = {
      disk.main = {
        type = "disk";
        device = "/dev/INSTALLER_DISK_REPLACE";
        content = {
          type = "gpt";
          partitions = {
            ESP = {
              size = "1G";
              type = "EF00";
              content = {
                type = "filesystem";
                format = "vfat";
                mountpoint = "/boot";
                extraArgs = [
                  "-n"
                  "BOOT"
                ];
                mountOptions = [
                  "noauto"
                  "x-systemd.automount"
                  "fmask=0077"
                  "dmask=0077"
                ];
              };
            };

            root = {
              size = "100%";
              content =
                if cfg.encryption then
                  {
                    type = "luks";
                    name = "nixos";
                    extraFormatArgs = [
                      "--label"
                      "nixos-encrypted"
                    ];
                    passwordFile = "/tmp/secret.key";
                    initrdUnlock = true;
                    settings = lib.optionalAttrs cfg.ssdOptimizations {
                      allowDiscards = true;
                      bypassWorkqueues = true;
                    };
                    content = {
                      type = "zfs";
                      pool = "nixos";
                    };
                  }
                else
                  {
                    type = "zfs";
                    pool = "nixos";
                  };
            };
          };
        };
      };

      zpool.nixos = {
        type = "zpool";
        options = {
          ashift = "12";
          autotrim = if cfg.ssdOptimizations then "on" else "off";
          compatibility = "openzfs-${zfsMajorMinor}-linux";
        };
        rootFsOptions = {
          compression = "zstd";
          acltype = "posixacl";
          xattr = "sa";
          atime = "off";
          mountpoint = "none";
          normalization = "formD";
          dnodesize = "auto";
        };
        datasets = {
          root = {
            type = "zfs_fs";
            mountpoint = "/";
            postCreateHook = "zfs snapshot nixos/root@blank";
            options = {
              mountpoint = "legacy";
              reservation = "100M";
            };
          };
          nix = {
            type = "zfs_fs";
            mountpoint = "/nix";
            options.mountpoint = "legacy";
          };
          persist = {
            type = "zfs_fs";
            mountpoint = "/persist";
            options.mountpoint = "legacy";
          };
        };
      };
    };
  };
}
