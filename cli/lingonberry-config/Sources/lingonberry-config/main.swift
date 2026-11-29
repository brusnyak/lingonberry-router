import Foundation

struct Config: Codable {
    var port: Int
    var default_worker: String
    var max_inflight_per_key: Int
    var rpm_per_key: Int
    var provider_rpm: [String: Int]
    var cooldown_s: Int
    var lease_wait_s: Int
    var excluded_agents: [String]
}

func main() {
    let home = FileManager.default.homeDirectoryForCurrentUser
    let lingonberryHome = home.appendingPathComponent(".lingonberry")
    let configPath = lingonberryHome.appendingPathComponent("config.json")
    let piAgentDir = home.appendingPathComponent(".pi/agent")
    let piAuthPath = piAgentDir.appendingPathComponent("auth.json")
    let piModelsPath = piAgentDir.appendingPathComponent("models.json")

    func loadConfig() -> Config? {
        guard let data = try? Data(contentsOf: configPath) else { return nil }
        return try? JSONDecoder().decode(Config.self, from: data)
    }

    func saveConfig(_ cfg: Config) {
        try? FileManager.default.createDirectory(at: lingonberryHome, withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        if let data = try? encoder.encode(cfg) {
            try? data.write(to: configPath)
        }
    }

    func envValue(_ key: String) -> String? {
        if let v = ProcessInfo.processInfo.environment[key], !v.isEmpty { return v }
        return nil
    }

    func printStatus() {
        print("=== Lingonberry Router Config ===")
        print()

        if let cfg = loadConfig() {
            print("Config: \(configPath.path)")
            print("  port: \(cfg.port)")
            print("  default_worker: \(cfg.default_worker)")
            print("  max_inflight_per_key: \(cfg.max_inflight_per_key)")
            print("  rpm_per_key: \(cfg.rpm_per_key)")
            print("  provider_rpm: \(cfg.provider_rpm)")
            print("  cooldown_s: \(cfg.cooldown_s)")
            print("  lease_wait_s: \(cfg.lease_wait_s)")
            print("  excluded_agents: \(cfg.excluded_agents.joined(separator: ", "))")
        } else {
            print("Config: not found (run 'lingonberry-config init')")
        }
        print()

        print("API Keys (from environment):")
        let keyNames = ["NIM_1", "NIM_2", "NIM_3", "NIM_4", "NIM_5", "GOOGLE_STUDIO_API", "GROQ_API_KEY", "OPENROUTER_API_KEY"]
        let keyProviders = ["nim", "nim", "nim", "nim", "nim", "google", "groq", "openrouter"]
        for i in 0..<keyNames.count {
            let name = keyNames[i]
            let provider = keyProviders[i]
            let value = envValue(name)
            let status = value != nil ? "set" : "missing"
            let masked = value.map { "\($0.prefix(4))...\($0.suffix(4))" } ?? "—"
            print("  \(name) (\(provider)): \(status) [\(masked)]")
        }
        print()

        print("Pi-rust config:")
        if let authData = try? Data(contentsOf: piAuthPath),
           let auth = try? JSONSerialization.jsonObject(with: authData) as? [String: Any] {
            print("  \(piAuthPath.path): \(auth.keys.joined(separator: ", "))")
        } else {
            print("  \(piAuthPath.path): not found")
        }
        if let modelsData = try? Data(contentsOf: piModelsPath),
           let models = try? JSONSerialization.jsonObject(with: modelsData) as? [String: Any],
           let providers = models["providers"] as? [String: Any] {
            print("  \(piModelsPath.path): \(providers.keys.joined(separator: ", "))")
        } else {
            print("  \(piModelsPath.path): not found")
        }
    }

    func initConfig() {
        try? FileManager.default.createDirectory(at: lingonberryHome, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: lingonberryHome.appendingPathComponent("logs"), withIntermediateDirectories: true)

        let cfg = Config(
            port: 8799,
            default_worker: "pi",
            max_inflight_per_key: 3,
            rpm_per_key: 30,
            provider_rpm: ["nim": 40],
            cooldown_s: 60,
            lease_wait_s: 30,
            excluded_agents: ["cline"]
        )
        saveConfig(cfg)
        print("✓ Config initialized at \(configPath.path)")

        try? FileManager.default.createDirectory(at: piAgentDir, withIntermediateDirectories: true)
        print("✓ Pi-rust dir created at \(piAgentDir.path)")
    }

    func ensureApiToken() -> String {
        let tokenPath = lingonberryHome.appendingPathComponent("api.token")
        if let raw = try? String(contentsOf: tokenPath, encoding: .utf8) {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                return trimmed
            }
        }
        try? FileManager.default.createDirectory(at: lingonberryHome, withIntermediateDirectories: true)
        let generated = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
            + UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        try? generated.write(to: tokenPath, atomically: true, encoding: .utf8)
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: tokenPath.path)
        return generated
    }

    func configurePiRust() {
        try? FileManager.default.createDirectory(at: piAgentDir, withIntermediateDirectories: true)

        let port = loadConfig()?.port ?? 8799
        let token = ensureApiToken()
        let proxyBaseUrl = "http://127.0.0.1:\(port)/v1"

        // Never persist upstream API keys into plaintext auth.json. Use loopback proxy token only.
        let auth: [String: Any] = [
            "nim": ["type": "api_key", "key": token],
            "google": ["type": "api_key", "key": token],
            "groq": ["type": "api_key", "key": token],
            "openrouter": ["type": "api_key", "key": token]
        ]

        if let authData = try? JSONSerialization.data(withJSONObject: auth, options: [.prettyPrinted, .sortedKeys]) {
            try? authData.write(to: piAuthPath)
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: piAuthPath.path)
            print("✓ Wrote proxy-backed \(piAuthPath.path) (no plaintext upstream keys stored)")
        }

        let providers: [String: Any] = [
            "nim": [
                "baseUrl": proxyBaseUrl,
                "api": "openai-completions",
                "apiKey": token,
                "models": [["id": "nvidia/nemotron-3.5-super-vl-120b-a12b", "name": "Nemotron 3.5 Super VL 120B"]]
            ],
            "google": [
                "baseUrl": proxyBaseUrl,
                "api": "openai-completions",
                "apiKey": token,
                "models": [["id": "gemini-2.5-flash", "name": "Gemini 2.5 Flash"]]
            ],
            "groq": [
                "baseUrl": proxyBaseUrl,
                "api": "openai-completions",
                "apiKey": token,
                "models": [["id": "llama-3.3-70b-versatile", "name": "Llama 3.3 70B Versatile"]]
            ],
            "openrouter": [
                "baseUrl": proxyBaseUrl,
                "api": "openai-completions",
                "apiKey": token,
                "models": [["id": "openrouter/auto", "name": "OpenRouter Auto"]]
            ]
        ]

        let models: [String: Any] = ["providers": providers]
        if let modelsData = try? JSONSerialization.data(withJSONObject: models, options: [.prettyPrinted, .sortedKeys]) {
            try? modelsData.write(to: piModelsPath)
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: piModelsPath.path)
            print("✓ Wrote loopback-proxied \(piModelsPath.path) pointing at \(proxyBaseUrl)")
        }
    }

    let args = Array(CommandLine.arguments.dropFirst())
    if args.isEmpty {
        printStatus()
    } else {
        switch args[0] {
        case "status":
            printStatus()
        case "init":
            initConfig()
        case "config-pi":
            configurePiRust()
        case "setup":
            initConfig()
            configurePiRust()
        default:
            print("Usage: lingonberry-config [status|init|config-pi|setup]")
        }
    }
}

main()
