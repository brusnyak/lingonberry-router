cask "lingonberry-router" do
  version "0.1.0"
  sha256 :no_check

  url "https://github.com/lingonberry-router/lingonberry-router/releases/download/v#{version}/Lingonberry-Router.dmg"
  name "Lingonberry Router"
  desc "Local reasoning router, skill selector, and menu bar supervisor for macOS coding agents"
  homepage "https://github.com/lingonberry-router/lingonberry-router"

  depends_on macos: ">= :sonoma"

  app "Lingonberry Router.app"
  binary "#{appdir}/Lingonberry Router.app/Contents/MacOS/lingonberry-core"

  zap trash: [
    "~/.lingonberry",
    "~/Library/Preferences/dev.lingonberry.router.plist",
  ]
end
