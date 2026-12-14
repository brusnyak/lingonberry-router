import AppKit
import Foundation

/// Menu bar "Update": rebuild from the local source tree and install it with scripts/install_app.sh.
/// The script runs detached (it restarts this app), logging to ~/Library/Logs/Lingonberry-install.log.
enum InstallRebuilt {
    static var logPath: String {
        NSHomeDirectory() + "/Library/Logs/Lingonberry-install.log"
    }

    /// Source tree: $LINGONBERRY_SOURCE, then ~/.lingonberry/source_root, then ~/Developer/lingonberry-router.
    static func sourceRoot() -> String? {
        let fm = FileManager.default
        var candidates: [String] = []
        if let env = ProcessInfo.processInfo.environment["LINGONBERRY_SOURCE"], !env.isEmpty { candidates.append(env) }
        if let saved = try? String(contentsOfFile: NSHomeDirectory() + "/.lingonberry/source_root", encoding: .utf8) {
            candidates.append(saved.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        candidates.append(NSHomeDirectory() + "/Developer/lingonberry-router")
        return candidates.first { fm.isExecutableFile(atPath: $0 + "/scripts/install_rebuilt.sh") }
    }

    @MainActor
    static func confirmAndRun() {
        let alert = NSAlert()
        guard let root = sourceRoot() else {
            alert.messageText = "Source tree not found"
            alert.informativeText = "Set LINGONBERRY_SOURCE or write the repo path to ~/.lingonberry/source_root."
            alert.runModal()
            return
        }
        alert.messageText = "Install rebuilt build?"
        alert.informativeText = "Builds \(root) and replaces the installed app. The previous app is kept for rollback. The menu bar app restarts. Log: \(logPath)"
        alert.addButton(withTitle: "Build and install")
        alert.addButton(withTitle: "Cancel")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let task = Process()
        task.executableURL = URL(fileURLWithPath: "/bin/zsh")
        task.arguments = ["-c", "LINGONBERRY_SOURCE='\(root)' nohup '\(root)/scripts/install_rebuilt.sh' >/dev/null 2>&1 &"]
        try? task.run()
    }
}
