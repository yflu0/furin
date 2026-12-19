cask "furin" do
  arch arm: "arm64"

  version "0.1.0"
  sha256 "df3ab50bb0e829115c50194732b4a82ff71a1b13442c1241822503a88e815360"

  url "https://github.com/yflu0/furin/releases/download/v#{version}/Furin-#{version}-#{arch}.dmg"
  name "Furin"
  desc "Local watch and wake daemon for agent sessions"
  homepage "https://github.com/yflu0/furin"

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Furin.app"
  binary "#{appdir}/Furin.app/Contents/Resources/bin/furin"

  uninstall launchctl: ["sh.furin.daemon", "sh.furin.sense"],
            delete:    [
              "~/Library/LaunchAgents/sh.furin.daemon.plist",
              "~/Library/LaunchAgents/sh.furin.sense.plist",
              "~/Library/Application Support/Google/Chrome/NativeMessagingHosts/sh.furin.bridge.json",
            ]

  zap trash: "~/.furin"

  caveats <<~EOS
    Run furin service install, then furin doctor to check the helper and permissions.
    Use furin skill install for agent instructions and furin mcp install for a client config.
  EOS
end
