{
  config,
  lib,
  pkgs,
  inputs,
  mkSandbox,
  zypakPkg,
  ...
}:
with lib;
let
  spicePkgs = inputs.spicetify-nix.legacyPackages.${pkgs.stdenv.hostPlatform.system};
  pmparser = pkgs.stdenv.mkDerivation {
    pname = "pmparser";
    version = "1.0";
    src = inputs.pmparser;
    patchPhase = ''
      substituteInPlace Makefile \
        --replace 'CFLAGS=-std=gnu99 -pedantic  -Wall' 'CFLAGS=-std=gnu99 -pedantic -fpic -Wall'
    '';
    installPhase = ''
      rm -rf .git
      cp -r ./. $out
    '';
  };
  libcef = pkgs.stdenv.mkDerivation {
    pname = "libcef-transparency-linux";
    version = "1.0";
    src = inputs.libcef-transparency-linux;
    patches = [ ../../../stuff/patches/libcef-wayland-transparency.patch ];
    buildPhase = ''
      gcc -O3 -Wall -Wno-parentheses -masm=intel -I${pmparser}/include -shared -fpic -z defs -std=c++23 -o patcher_lib.so patcher_lib.cc -lc -l:libpmparser.a -L${pmparser}/build
    '';
    installPhase = ''
      cp -r ./. $out
    '';
  };
  hazy_orig = inputs.hazy;
  hazy = pkgs.runCommand "patch-hazy" { } ''
    cp -r --no-preserve=mode ${hazy_orig} $out

    cat > "$out/theme.js" <<'EOF'
    (() => {
      const defBg = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
      if (localStorage.getItem("hazy:startupBg") === null) localStorage.setItem("hazy:startupBg", defBg);
      if (localStorage.getItem("UseCustomBackground") === null) localStorage.setItem("UseCustomBackground", "true");
      if (localStorage.getItem("UseCustomColor") === null) localStorage.setItem("UseCustomColor", "true");
      if (localStorage.getItem("CustomColor") === null) localStorage.setItem("CustomColor", "#2e7eff");
      const makeTransparent = (el) => el?.style.setProperty("background-color", "transparent", "important");
      const applyRoot = () => {
        makeTransparent(document.documentElement);
        makeTransparent(document.body);
        const top = document.querySelector(".Root__top-container");
        if (!top) return false;
        makeTransparent(top);
        makeTransparent(top.closest(".Root"));
        return true;
      };
      if (!applyRoot()) {
        const obs = new MutationObserver(() => {
          if (applyRoot()) obs.disconnect();
        });
        obs.observe(document.documentElement, { childList: true, subtree: true });
      }
    })();
    EOF

    sed -E \
      -e 's~https://i\.imgur\.com/Wl2D0h0\.png~data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=~g' \
      -e 's~#ffc0ea~#2e7eff~g' \
      -e 's~#30bf63~#2e7eff~g' \
      -e 's~(UseCustom(Background|Color)[[:space:]]*:[[:space:]]*)false~\1true~g' \
      -e 's~(parseStored\("UseCustom(Background|Color)",[[:space:]]*)false~\1true~g' \
      -e '/id:[[:space:]]*"UseCustom(Background|Color)"/,/\}/ s~(defVal:[[:space:]]*)false~\1true~' \
      -e 's~!startImage\.startsWith\("data:image"\)~true~g' \
      "$out/hazy.js" >> "$out/theme.js"
    rm -f "$out/hazy.js"
    grep -q 'const defImage = "data:image/png;base64,' "$out/theme.js"
    grep -q '#2e7eff' "$out/theme.js"
    ! grep -qE 'UseCustom(Background|Color).*false' "$out/theme.js"

    cp "$out/app.css" "$out/user.css"
    cat >> "$out/user.css" <<'EOF'

    html,
    body,
    .Root,
    .Root__top-container {
      background-color: transparent !important;
    }

    .encore-dark-theme,
    .encore-dark-theme .encore-base-set {
      --background-base: transparent;
    }
    EOF
  '';
  cfg = config.spicetify;
in
{
  options.spicetify = {
    enable = mkEnableOption "spotify with theme";
  };

  imports = [ inputs.spicetify-nix.homeManagerModules.default ];
  config = mkIf cfg.enable {
    home.packages = [
      (mkSandbox {
        appId = "com.spotify.Client";
        network = "singbox";
        pulse = "sandboxed";
        gpu = true;
        wayland.mode = "sandboxed";
        portals = false;
        flatpak_portal = true;
        seccomp.arch.x86_64.allow = [ "capset" ];
        dbus.owns = [ "org.mpris.MediaPlayer2.spotify" ];
        package = config.programs.spicetify.spicedSpotify.overrideAttrs {
          fixupPhase = ''
            runHook preFixup

            wrapProgramShell $out/share/spotify/spotify \
              ''${gappsWrapperArgs[@]} \
              --prefix LD_LIBRARY_PATH : "$librarypath" \
              --prefix LD_AUDIT : "${libcef}/patcher_lib.so" \
              --set ZYPAK_CEF_LIBRARY_PATH "$out/share/spotify/libcef.so"

            substituteInPlace $out/share/spotify/spotify \
              --replace-fail \
                "exec -a \"\$0\" \"$out/share/spotify/.spotify-wrapped\"" \
                "exec ${zypakPkg}/bin/zypak-wrapper \"$out/share/spotify/.spotify-wrapped\""

            runHook postFixup
          '';
        };
      })
    ];
    programs.spicetify = {
      enabledExtensions = with spicePkgs.extensions; [
        adblock
        hidePodcasts
        shuffle
      ];
      theme = {
        name = "Hazy";
        src = hazy;
        injectCss = true;
        injectThemeJs = true;
        replaceColors = true;
        homeConfig = true;
        overwriteAssets = true;
      };
    };
  };
}
