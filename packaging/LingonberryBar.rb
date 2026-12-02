cask "lingonberry-router" do
  version "0.1.0"
  sha256 :no_check

  url "https://github.com/brusnyak/lingonberry-router/releases/download/v#{version}/Lingonberry-Router.dmg"
  name "Lingonberry Router"
  desc "Local context-hygiene check, <1.5 KB skill brief, and SwiftUI menu bar router for macOS coding agents"
  homepage "https://github.com/brusnyak/lingonberry-router"

  depends_on macos: ">= :sonoma"

  app "Lingonberry Router.app"
  binary "#{appdir}/Lingonberry Router.app/Contents/MacOS/lingonberry-core"
  binary "#{appdir}/Lingonberry Router.app/Contents/MacOS/lingonberry"

  caveats <<~EOS
    Lingonberry Router is ad-hoc signed. If you installed without `--no-quarantine`,
    clear Gatekeeper quarantine once before opening:
      brew install --cask --no-quarantine ./packaging/LingonberryBar.rb
      # or:
      xattr -dr com.apple.quarantine "#{appdir}/Lingonberry Router.app"

    Run pre-flight context audit in any repo:
      lingonberry check .
  EOS

  zap trash: [
    "~/.lingonberry",
    "~/Library/Preferences/dev.lingonberry.router.plist",
  ]
end
