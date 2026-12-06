import SwiftUI

// The Command Line Tools toolchain cannot load SwiftUIMacros, so `@State` fails to build.
// The alias names the property-wrapper struct directly. Use `@ViewState`, not `@State`.
typealias ViewState = SwiftUI.State

struct SetupPanelView: View {
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    // Keychain add form
    @ViewState private var provider: String = "nim"
    @ViewState private var label: String = "default"
    @ViewState private var apiKey: String = ""
    @ViewState private var costTier: String = "free_tier"
    @ViewState private var baseUrl: String = ""
    @ViewState private var model: String = ""
    @ViewState private var rpmLimitText: String = "30"

    // Self-config target selection
    @ViewState private var selectedTargets: Set<String> = []
    @ViewState private var didSeedTargets: Bool = false

    // Overnight & Kiro Spec form
    @ViewState private var budgetUsdText: String = "0"
    @ViewState private var maxRunsText: String = "5"
    @ViewState private var didSeedOvernight: Bool = false
    @ViewState private var specTitle: String = ""
    @ViewState private var specGoal: String = ""
    @ViewState private var specGlobs: String = "core/src/**"
    @ViewState private var specGate: String = "test"
    @ViewState private var specSandbox: String = "docker"

    // Vaults & Prompts
    @ViewState private var vaultPathsText: String = "~/.lingonberry/skills, ~/.claude/skills, ~/.agent-skills"
    @ViewState private var skillQuery: String = ""
    @ViewState private var briefTaskInput: String = ""
    @ViewState private var briefUseRerank: Bool = false
    @ViewState private var selectedPromptId: String = ""
    @ViewState private var promptTargetVar: String = "core/src/main.rs"

    // Trust & Hygiene
    @ViewState private var trustPathInput: String = FileManager.default.currentDirectoryPath
    @ViewState private var trustProfilesInput: String = ""
    @ViewState private var hygieneVacuum: Bool = false

    // Learning, Anti-Stall & Hermes
    @ViewState private var autoPromoteDag: Bool = false
    @ViewState private var hermesAutoPropose: Bool = true
    @ViewState private var hermesAutoApplyPassed: Bool = false
    @ViewState private var stallTimeoutText: String = "180"
    @ViewState private var ownerChannelIdsText: String = ""

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            // Top bar
            HStack(spacing: 8) {
                Button(action: { store.showSetup = false }) {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 10, weight: .semibold))
                        Text("Back")
                            .font(mono(10.5, .medium))
                    }
                    .foregroundStyle(theme.text)
                    .padding(.horizontal, 8)
                    .frame(height: 24)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(theme.border))
                }
                .buttonStyle(.plain)
                .focusable(false)

                Text("Setup & Safety")
                    .font(mono(12, .semibold))
                    .foregroundStyle(theme.text)

                Spacer()

                ForEach(SetupTab.allCases) { tab in
                    Button(action: { store.setupTab = tab }) {
                        Text(tab.rawValue)
                            .font(mono(10, store.setupTab == tab ? .semibold : .regular))
                            .foregroundStyle(store.setupTab == tab ? theme.card : theme.textMuted)
                            .padding(.horizontal, 9)
                            .frame(height: 24)
                            .background(store.setupTab == tab ? theme.accent : theme.card2)
                            .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                }
            }

            if let err = store.actionError {
                Text(err)
                    .font(mono(10))
                    .foregroundStyle(theme.err)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(theme.err.opacity(0.10))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            } else if let ok = store.actionNotice {
                Text(ok)
                    .font(mono(10))
                    .foregroundStyle(theme.ok)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(theme.ok.opacity(0.10))
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            }

            switch store.setupTab {
            case .keys:
                keysTab
            case .selfConfig:
                selfConfigTab
            case .overnight:
                overnightTab
            case .vaults:
                vaultsTab
            case .trust:
                trustTab
            case .learning:
                learningTab
            }
        }
        .padding(14)
        .onAppear {
            Task { await store.loadSetupDetails() }
            seedFormDefaults()
        }
    }

    private func seedFormDefaults() {
        if !didSeedTargets, let targets = store.selfConfigPlan?.targets {
            selectedTargets = Set(targets.map { $0.path })
            didSeedTargets = true
        }
        if !didSeedOvernight, let ov = store.overnight {
            budgetUsdText = String(format: "%.0f", ov.nightly_budget_usd)
            maxRunsText = "\(ov.max_runs_per_night)"
            didSeedOvernight = true
        }
    }

    // MARK: - Tab 1: Keychain & Providers

    private var keysTab: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Add Key to macOS Keychain")
                    .font(mono(11, .semibold))
                    .foregroundStyle(theme.textMuted)

                HStack(spacing: 8) {
                    Picker("Provider", selection: $provider) {
                        Text("nim (free)").tag("nim")
                        Text("groq (free)").tag("groq")
                        Text("google (free)").tag("google")
                        Text("openrouter").tag("openrouter")
                        Text("openai (paid)").tag("openai")
                        Text("anthropic (paid)").tag("anthropic")
                        Text("custom").tag("custom")
                    }
                    .labelsHidden()
                    .frame(width: 140)
                    .onChange(of: provider) { _, newVal in
                        if newVal == "openai" || newVal == "anthropic" {
                            costTier = "metered_paid"
                        } else if newVal == "ollama" {
                            costTier = "local"
                        } else {
                            costTier = "free_tier"
                        }
                    }

                    Picker("Tier", selection: $costTier) {
                        Text("free_tier").tag("free_tier")
                        Text("local").tag("local")
                        Text("metered_paid").tag("metered_paid")
                    }
                    .labelsHidden()
                    .frame(width: 120)

                    TextField("label (e.g. main)", text: $label)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10.5))

                    TextField("rpm", text: $rpmLimitText)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10.5))
                        .frame(width: 58)
                }

                HStack(spacing: 8) {
                    SecureField("Paste API key (stored encrypted in macOS Keychain)", text: $apiKey)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10.5))

                    Button(action: {
                        Task {
                            let rpm = Int(rpmLimitText.trimmingCharacters(in: .whitespaces))
                            let ok = await store.addKeychainKey(
                                provider: provider,
                                label: label,
                                apiKey: apiKey,
                                costTier: costTier,
                                baseUrl: baseUrl.isEmpty ? nil : baseUrl,
                                model: model.isEmpty ? nil : model,
                                rpmLimit: rpm
                            )
                            if ok { apiKey = "" }
                        }
                    }) {
                        Text(store.isBusyAction ? "Verifying…" : "Verify & Save")
                            .font(mono(10.5, .medium))
                            .foregroundStyle(theme.card)
                            .padding(.horizontal, 12)
                            .frame(height: 26)
                            .background(apiKey.trimmingCharacters(in: .whitespaces).isEmpty ? theme.textDim : theme.accent)
                            .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                    .buttonStyle(.plain)
                    .disabled(store.isBusyAction || apiKey.trimmingCharacters(in: .whitespaces).isEmpty)
                }

                HStack(spacing: 8) {
                    TextField("Optional base_url (required for custom)", text: $baseUrl)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    TextField("Optional default model", text: $model)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Discovered & Keychain Slots")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Text("\(store.workers.count) total")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }

                if store.workers.isEmpty {
                    Text("No API keys configured yet. Add a free NVIDIA NIM, Groq, or Google AI Studio key above, or start Ollama locally.")
                        .font(mono(10))
                        .foregroundStyle(theme.textDim)
                } else {
                    ForEach(store.workers) { slot in
                        HStack(spacing: 8) {
                            Circle()
                                .fill(slot.isCooling ? theme.warn : theme.ok)
                                .frame(width: 6, height: 6)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(slot.name)
                                    .font(mono(10.5, .medium))
                                    .foregroundStyle(theme.text)
                                Text("\(slot.provider ?? "other") · \(slot.cost_tier ?? "free_tier") · \(slot.rpm_limit) rpm")
                                    .font(mono(9.5))
                                    .foregroundStyle(theme.textDim)
                            }
                            Spacer()
                            if slot.isCooling {
                                Button("Reset") {
                                    Task { await store.resetKeyCooldown(slot.name) }
                                }
                                .buttonStyle(.plain)
                                .font(mono(9.5, .medium))
                                .foregroundStyle(theme.warn)
                            }
                            Button("Test") {
                                Task { await store.testKeySlot(slot.name) }
                            }
                            .buttonStyle(.plain)
                            .font(mono(9.5, .medium))
                            .foregroundStyle(theme.text)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(theme.card2)
                            .clipShape(RoundedRectangle(cornerRadius: 5))

                            if slot.name.hasPrefix("kc:") {
                                Button("Remove") {
                                    Task { await store.deleteKeySlot(slot.name) }
                                }
                                .buttonStyle(.plain)
                                .font(mono(9.5, .medium))
                                .foregroundStyle(theme.err)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(theme.err.opacity(0.10))
                                .clipShape(RoundedRectangle(cornerRadius: 5))
                            }
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 6)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 7))
                    }
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
        }
    }

    // MARK: - Tab 2: Self-Config & pi-rust

    private var selfConfigTab: some View {
        VStack(alignment: .leading, spacing: 10) {
            // Readiness & pi-rust card
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Execution Layer & Readiness")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    if let mode = store.readiness?.mode {
                        Text(mode)
                            .font(mono(9.5, .semibold))
                            .foregroundStyle(mode == "full" ? theme.ok : theme.warn)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(theme.card2)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                    }
                }

                if let r = store.readiness {
                    HStack(spacing: 16) {
                        statusPill("pi-rust", r.pi_installed ? "ready" : "missing", r.pi_installed ? theme.ok : theme.warn)
                        statusPill("mini-harness", r.mini_harness_ready ? "seeded" : "missing", r.mini_harness_ready ? theme.ok : theme.warn)
                        statusPill("agents", "\(r.agents_count)", theme.text)
                        statusPill("free keys", "\(r.free_keys_count)", r.free_keys_count > 0 ? theme.ok : theme.warn)
                        statusPill("skills", "\(r.external_skills_count)", theme.text)
                    }

                    HStack(spacing: 8) {
                        if !r.pi_installed {
                            Button(action: { Task { await store.installPiRust() } }) {
                                Text(store.isBusyAction ? "Installing pi-rust…" : "Install pi-rust")
                                    .font(mono(10.5, .medium))
                                    .foregroundStyle(theme.card)
                                    .padding(.horizontal, 12)
                                    .frame(height: 26)
                                    .background(theme.accent)
                                    .clipShape(RoundedRectangle(cornerRadius: 6))
                            }
                            .buttonStyle(.plain)
                            .disabled(store.isBusyAction)
                        }

                        Button(action: { Task { await store.rescanAll() } }) {
                            Text("Rescan Machine")
                                .font(mono(10.5, .medium))
                                .foregroundStyle(theme.text)
                                .padding(.horizontal, 10)
                                .frame(height: 26)
                                .background(theme.card2)
                                .clipShape(RoundedRectangle(cornerRadius: 6))
                                .overlay(RoundedRectangle(cornerRadius: 6).stroke(theme.border))
                        }
                        .buttonStyle(.plain)
                        .disabled(store.isBusyAction)
                    }

                    ForEach(r.recommendations, id: \.self) { rec in
                        Text("• \(rec)")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textMuted)
                    }
                }

                Divider().background(theme.borderSoft)

                HStack(spacing: 10) {
                    Toggle("Launch Lingonberry Router at Login", isOn: Binding(
                        get: { store.launchAtLogin },
                        set: { store.setLaunchAtLogin($0) }
                    ))
                    .toggleStyle(.checkbox)
                    .font(mono(10))
                    Spacer()
                    Text("CLI bundled in app")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            // Reversible MCP tools & UserPromptSubmit brief hook
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Text("MCP Server, Brief Hook & Agent Wiring")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    if let plan = store.selfConfigPlan {
                        Button("Remove Wiring") {
                            Task { await store.removeSelfConfig() }
                        }
                        .buttonStyle(.plain)
                        .font(mono(10, .medium))
                        .foregroundStyle(theme.err)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(theme.err.opacity(0.10))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                        .disabled(store.isBusyAction)

                        Button("Apply Selected") {
                            let chosen = selectedTargets.isEmpty
                                ? plan.targets.map { $0.path }
                                : Array(selectedTargets)
                            Task { await store.applySelfConfig(targets: chosen) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(10, .medium))
                        .foregroundStyle(theme.card)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .background(theme.accent)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                        .disabled(store.isBusyAction)
                    }
                }

                if let plan = store.selfConfigPlan {
                    Text("Root: \(plan.preferred_root) · \(plan.strategy)")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                    ForEach(plan.targets) { t in
                        let isSelected = selectedTargets.contains(t.path) || (!didSeedTargets)
                        HStack(spacing: 8) {
                            Button(action: {
                                if !didSeedTargets {
                                    selectedTargets = Set(plan.targets.map { $0.path })
                                    didSeedTargets = true
                                }
                                if selectedTargets.contains(t.path) {
                                    selectedTargets.remove(t.path)
                                } else {
                                    selectedTargets.insert(t.path)
                                }
                            }) {
                                Image(systemName: isSelected ? "checkmark.square.fill" : "square")
                                    .foregroundStyle(isSelected ? theme.accent : theme.textDim)
                            }
                            .buttonStyle(.plain)

                            VStack(alignment: .leading, spacing: 1) {
                                Text("\(t.target) (\(t.scope))")
                                    .font(mono(10, .medium))
                                    .foregroundStyle(theme.text)
                                Text(t.path)
                                    .font(mono(9))
                                    .foregroundStyle(theme.textDim)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                            Spacer()
                            Text(t.status)
                                .font(mono(9.5, .medium))
                                .foregroundStyle(t.status == "applied" ? theme.ok : theme.warn)
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                } else {
                    Text("Loading MCP & hook configuration plan…")
                        .font(mono(10))
                        .foregroundStyle(theme.textDim)
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            if let gw = store.gateway {
                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Zero-Hosting Channel Gateway & Shared Memory")
                            .font(mono(11, .semibold))
                            .foregroundStyle(theme.textMuted)
                        Spacer()
                        Text("\(gw.entries_count) memory notes")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                    }
                    ForEach(gw.channels) { ch in
                        HStack(spacing: 8) {
                            Circle()
                                .fill(ch.connected ? theme.ok : theme.textDim)
                                .frame(width: 5, height: 5)
                            Text(ch.label)
                                .font(mono(10, .medium))
                                .foregroundStyle(theme.text)
                            Text(ch.transport)
                                .font(mono(9))
                                .foregroundStyle(theme.textDim)
                            Spacer()
                            Text(ch.connected ? "connected" : "standby")
                                .font(mono(9, .medium))
                                .foregroundStyle(ch.connected ? theme.ok : theme.textDim)
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                }
                .padding(12)
                .background(theme.card)
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
            }
        }
    }

    // MARK: - Tab 3: Overnight & Safety

    private var overnightTab: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Overnight Proposal Queue (Owner Approval Required)")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    let enabled = store.overnight?.enabled ?? false
                    Button(enabled ? "Enabled" : "Off") {
                        Task {
                            await store.toggleOvernight(
                                enabled: !enabled,
                                budgetUsd: Double(budgetUsdText) ?? 0,
                                maxRuns: Int(maxRunsText) ?? 5
                            )
                        }
                    }
                    .buttonStyle(.plain)
                    .font(mono(10, .semibold))
                    .foregroundStyle(enabled ? theme.card : theme.text)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(enabled ? theme.ok : theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }

                HStack(spacing: 8) {
                    Text("Max paid $/night:")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                    TextField("0", text: $budgetUsdText)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                        .frame(width: 56)

                    Text("Max runs:")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                    TextField("5", text: $maxRunsText)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                        .frame(width: 48)

                    Button("Save Policy") {
                        Task {
                            await store.toggleOvernight(
                                enabled: store.overnight?.enabled ?? false,
                                budgetUsd: Double(budgetUsdText) ?? 0,
                                maxRuns: Int(maxRunsText) ?? 5
                            )
                        }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.text)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))

                    Spacer()

                    Button("Scan Repos") {
                        Task { await store.scanOvernightProposals() }
                    }
                    .buttonStyle(.plain)
                    .font(mono(10, .medium))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(theme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .disabled(store.isBusyAction)
                }

                if let ov = store.overnight {
                    Text("Tonight: \(ov.runs_tonight)/\(ov.max_runs_per_night) runs · mode: \(ov.free_only ? "free-tier & local only" : String(format: "up to $%.2f", ov.nightly_budget_usd))")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            VStack(alignment: .leading, spacing: 6) {
                Text("Proposed & Recent Tickets")
                    .font(mono(11, .semibold))
                    .foregroundStyle(theme.textMuted)
                let tickets = store.overnight?.tickets ?? []
                if tickets.isEmpty {
                    Text("No overnight tickets queued. Click Scan Repos to propose isolated worktree checks.")
                        .font(mono(10))
                        .foregroundStyle(theme.textDim)
                } else {
                    ForEach(tickets.prefix(12)) { ticket in
                        VStack(alignment: .leading, spacing: 5) {
                            HStack(spacing: 6) {
                                Text(ticket.status)
                                    .font(mono(9, .semibold))
                                    .foregroundStyle(ticket.status == "done" ? theme.ok : (ticket.status == "pending_approval" ? theme.warn : theme.textMuted))
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 2)
                                    .background(theme.card)
                                    .clipShape(RoundedRectangle(cornerRadius: 4))
                                Text(ticket.title)
                                    .font(mono(10.5, .medium))
                                    .foregroundStyle(theme.text)
                                    .lineLimit(1)
                                Spacer()
                                Text(ticket.cost_tier)
                                    .font(mono(9))
                                    .foregroundStyle(theme.textDim)
                            }
                            Text(ticket.prompt)
                                .font(mono(9.5))
                                .foregroundStyle(theme.textMuted)
                                .lineLimit(2)
                            if let summary = ticket.summary, !summary.isEmpty {
                                Text(summary)
                                    .font(mono(9))
                                    .foregroundStyle(theme.textDim)
                                    .lineLimit(2)
                            }
                            if ticket.status == "pending_approval" {
                                HStack(spacing: 8) {
                                    Button("Approve (Free · Worktree)") {
                                        Task { await store.approveTicket(id: ticket.id, allowPaid: false) }
                                    }
                                    .buttonStyle(.plain)
                                    .font(mono(9.5, .medium))
                                    .foregroundStyle(theme.card)
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 4)
                                    .background(theme.ok)
                                    .clipShape(RoundedRectangle(cornerRadius: 5))

                                    Button("Defer") {
                                        Task { await store.deferTicket(id: ticket.id) }
                                    }
                                    .buttonStyle(.plain)
                                    .font(mono(9.5, .medium))
                                    .foregroundStyle(theme.textMuted)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(theme.card)
                                    .clipShape(RoundedRectangle(cornerRadius: 5))
                                }
                            }
                        }
                        .padding(8)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 7))
                    }
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            // Kiro Spec Lock
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Kiro Specs (SHA-256 Approved Scope)")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Text("\(store.specs.count) specs")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }

                HStack(spacing: 8) {
                    TextField("Spec title", text: $specTitle)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    TextField("Allowed path globs", text: $specGlobs)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                }
                HStack(spacing: 8) {
                    TextField("Goal & acceptance criteria", text: $specGoal)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    Picker("Sandbox", selection: $specSandbox) {
                        Text("docker").tag("docker")
                        Text("seatbelt").tag("seatbelt")
                    }
                    .labelsHidden()
                    .frame(width: 96)
                    Button("Draft Spec") {
                        let globs = specGlobs.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                        Task {
                            await store.createSpec(
                                title: specTitle,
                                goal: specGoal,
                                allowedPathGlobs: globs.isEmpty ? ["core/src/**"] : globs,
                                gateCmd: specGate,
                                sandboxTier: specSandbox,
                                maxBudgetUsd: Double(budgetUsdText) ?? 0
                            )
                            specTitle = ""
                            specGoal = ""
                        }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(specTitle.isEmpty || specGoal.isEmpty ? theme.textDim : theme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                    .disabled(store.isBusyAction || specTitle.isEmpty || specGoal.isEmpty)
                }

                ForEach(store.specs.prefix(8)) { spec in
                    HStack(spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(spec.title) (\(spec.status))")
                                .font(mono(10, .medium))
                                .foregroundStyle(theme.text)
                            Text("\(spec.sandbox_tier) · \(spec.allowed_path_globs.joined(separator: ", ")) · \(String(spec.sha256_digest.prefix(10)))")
                                .font(mono(9))
                                .foregroundStyle(theme.textDim)
                                .lineLimit(1)
                        }
                        Spacer()
                        if spec.status == "draft" {
                            Button("Sign & Approve") {
                                Task { await store.approveSpec(id: spec.spec_id) }
                            }
                            .buttonStyle(.plain)
                            .font(mono(9, .semibold))
                            .foregroundStyle(theme.card)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(theme.ok)
                            .clipShape(RoundedRectangle(cornerRadius: 4))
                        } else if spec.status == "approved" {
                            Button("Run Spec") {
                                Task { await store.runSpec(id: spec.spec_id) }
                            }
                            .buttonStyle(.plain)
                            .font(mono(9, .semibold))
                            .foregroundStyle(theme.card)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(theme.accent)
                            .clipShape(RoundedRectangle(cornerRadius: 4))
                        }
                    }
                    .padding(7)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
        }
    }

    // MARK: - Tab 4: Cold Skill Vaults & Prompt Library

    private var vaultsTab: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Context Hygiene & Unbloat (lingonberry check)")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Button("Scan Now") {
                        Task { await store.loadCheckReport() }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.text)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                    .disabled(store.isBusyAction)

                    if let chk = store.checkReport {
                        let archivable = chk.findings
                            .filter { $0.kind == "stale_unused" || $0.kind == "duplicate_trigger" }
                            .map { $0.name }
                        if !archivable.isEmpty {
                            Button("Archive \(archivable.count) Stale/Dup") {
                                Task { await store.archiveStaleSkills(archivable) }
                            }
                            .buttonStyle(.plain)
                            .font(mono(9.5, .semibold))
                            .foregroundStyle(theme.card)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 4)
                            .background(theme.warn)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                            .disabled(store.isBusyAction)
                        }
                    }
                }

                if let chk = store.checkReport {
                    HStack(spacing: 14) {
                        statusPill("Always-Loaded", "\(chk.summary.always_loaded_bytes) B", chk.summary.always_loaded_bytes > 4096 ? theme.warn : theme.ok)
                        statusPill("Active", "\(chk.summary.active_skills_count)", theme.text)
                        statusPill("Stale / Dup", "\(chk.summary.stale_count + chk.summary.duplicate_count)", (chk.summary.stale_count + chk.summary.duplicate_count) > 0 ? theme.warn : theme.ok)
                        statusPill("Cold Archive", "\(chk.summary.cold_archive_count)", theme.accent)
                        statusPill("Reclaimable", "~\(chk.summary.reclaimable_tokens) tok", theme.textMuted)
                    }

                    ForEach(chk.findings.prefix(5)) { finding in
                        HStack(spacing: 8) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("[\(finding.kind)] \(finding.name)")
                                    .font(mono(9.5, .semibold))
                                    .foregroundStyle(theme.text)
                                Text(finding.reason)
                                    .font(mono(8.5))
                                    .foregroundStyle(theme.textDim)
                                    .lineLimit(1)
                            }
                            Spacer()
                            if finding.kind == "stale_unused" || finding.kind == "duplicate_trigger" {
                                Button("Archive") {
                                    Task { await store.archiveStaleSkills([finding.name]) }
                                }
                                .buttonStyle(.plain)
                                .font(mono(9, .semibold))
                                .foregroundStyle(theme.card)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 3)
                                .background(theme.accent)
                                .clipShape(RoundedRectangle(cornerRadius: 4))
                                .disabled(store.isBusyAction)
                            }
                        }
                        .padding(6)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }

                    if !chk.archived.isEmpty {
                        ForEach(chk.archived.prefix(4)) { rec in
                            HStack(spacing: 8) {
                                Text("Archived: \(rec.name) (~\(rec.est_tokens) tok)")
                                    .font(mono(9.5))
                                    .foregroundStyle(theme.textMuted)
                                    .lineLimit(1)
                                Spacer()
                                Button("Restore") {
                                    Task { await store.restoreArchivedSkill(rec.name) }
                                }
                                .buttonStyle(.plain)
                                .font(mono(9, .medium))
                                .foregroundStyle(theme.ok)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 3)
                                .background(theme.card2)
                                .clipShape(RoundedRectangle(cornerRadius: 4))
                                .disabled(store.isBusyAction)
                            }
                        }
                    }
                } else {
                    Text("Click Scan Now to audit always-loaded prompts, duplicate skills, and zero-read items.")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Cold Skill Vaults & Progressive Disclosure")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Text("\(store.snapshot?.indexed_skills_count ?? store.skillSearchResults.count) indexed")
                        .font(mono(10, .medium))
                        .foregroundStyle(theme.accent)
                }

                HStack(spacing: 8) {
                    TextField("Vault directories (comma-separated)", text: $vaultPathsText)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    Button("Save Vaults") {
                        let paths = vaultPathsText.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
                        Task { await store.saveSkillVaults(paths: paths) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(theme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                    .disabled(store.isBusyAction)

                    Button("Reindex") {
                        Task { await store.reindexSkills() }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.text)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                }

                HStack(spacing: 8) {
                    TextField("Search FTS5 catalog (skills, commands, hooks, loops, agents)…", text: $skillQuery)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    Button("Search") {
                        Task { await store.searchSkills(query: skillQuery) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.text)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                }

                HStack(spacing: 8) {
                    TextField("Test compact brief (<1.5 KB) for a task…", text: $briefTaskInput)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    Toggle("Send task + matches to NIM", isOn: $briefUseRerank)
                        .help("Approves sending this task and matched asset metadata to NVIDIA NIM. Leave off for local-only selection.")
                        .toggleStyle(.checkbox)
                        .font(mono(9.5))
                    Button("Test Brief") {
                        Task { await store.testBrief(task: briefTaskInput, rerank: briefUseRerank) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(briefTaskInput.trimmingCharacters(in: .whitespaces).isEmpty ? theme.textDim : theme.ok)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                    .disabled(store.isBusyAction || briefTaskInput.trimmingCharacters(in: .whitespaces).isEmpty)
                }

                if let brief = store.briefPreview {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(brief.abstained ? "Abstained (no strong asset match)" : "Top \(brief.hits.count) brief hit(s)")
                                .font(mono(9.5, .semibold))
                                .foregroundStyle(brief.abstained ? theme.warn : theme.ok)
                            Spacer()
                            if brief.reranked {
                                Text("nim-1b reranked")
                                    .font(mono(9))
                                    .foregroundStyle(theme.accent)
                            }
                        }
                        ForEach(brief.hits) { hit in
                            HStack(spacing: 6) {
                                Text("[\(hit.kind)] \(hit.name)")
                                    .font(mono(9.5, .semibold))
                                    .foregroundStyle(theme.text)
                                Text(hit.one_line)
                                    .font(mono(9))
                                    .foregroundStyle(theme.textDim)
                                    .lineLimit(1)
                                Spacer()
                                Text(String(format: "%.2f", hit.score))
                                    .font(mono(9))
                                    .foregroundStyle(theme.accent)
                                    .monospacedDigit()
                            }
                        }
                    }
                    .padding(7)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }

                ForEach(store.skillSearchResults.prefix(6)) { skill in
                    HStack(spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(skill.name)\((skill.kind ?? "").isEmpty ? "" : " · \(skill.kind!)")")
                                .font(mono(10, .semibold))
                                .foregroundStyle(theme.text)
                            Text(skill.description.isEmpty ? skill.skill_path : skill.description)
                                .font(mono(9))
                                .foregroundStyle(theme.textDim)
                                .lineLimit(1)
                        }
                        Spacer()
                        Text("\(skill.source_kind) · ~\(skill.est_tokens) tok")
                            .font(mono(9))
                            .foregroundStyle(theme.textMuted)
                            .monospacedDigit()
                    }
                    .padding(6)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Prompt Templates (\(store.promptTemplates.count))")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    TextField("target variable", text: $promptTargetVar)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(9.5))
                        .frame(width: 220)
                }

                ForEach(store.promptTemplates.prefix(6)) { tpl in
                    HStack(spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(tpl.title) · \(tpl.category)")
                                .font(mono(10, .medium))
                                .foregroundStyle(theme.text)
                            Text(tpl.description)
                                .font(mono(9))
                                .foregroundStyle(theme.textDim)
                                .lineLimit(1)
                        }
                        Spacer()
                        Button("Render") {
                            selectedPromptId = tpl.id
                            var vars: [String: String] = [:]
                            for v in tpl.variables {
                                vars[v.name] = v.default_value ?? promptTargetVar
                            }
                            Task { await store.renderPrompt(id: tpl.id, variables: vars) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9, .medium))
                        .foregroundStyle(theme.accent)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(theme.card)
                        .clipShape(RoundedRectangle(cornerRadius: 4))
                    }
                    .padding(6)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }

                if let rendered = store.renderedPromptPreview {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text("Preview: \(rendered.title) (gate: \(rendered.recommended_gate))")
                                .font(mono(9.5, .semibold))
                                .foregroundStyle(theme.ok)
                            Spacer()
                            Button("Dispatch Template") {
                                Task {
                                    _ = await store.runPrompt(rendered.rendered_prompt, caller: "menubar", gate: rendered.recommended_gate)
                                    store.showSetup = false
                                }
                            }
                            .buttonStyle(.plain)
                            .font(mono(9, .semibold))
                            .foregroundStyle(theme.card)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(theme.ok)
                            .clipShape(RoundedRectangle(cornerRadius: 4))
                        }
                        Text(rendered.rendered_prompt)
                            .font(mono(9.5))
                            .foregroundStyle(theme.text)
                            .lineLimit(4)
                    }
                    .padding(8)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
        }
    }

    // MARK: - Tab 5: Workspace Trust & Data Hygiene

    private var trustTab: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Text("Workspace Secret Scope & Doctor")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    if let doc = store.doctorReport {
                        let statusText = !doc.ok ? "doctor failing" : (doc.dispatch_ready ? "healthy & ready" : "needs setup")
                        let statusColor: Color = !doc.ok ? theme.err : (doc.dispatch_ready ? theme.ok : theme.warn)
                        Text(statusText)
                            .font(mono(9.5, .semibold))
                            .foregroundStyle(statusColor)
                    }
                    Button("Re-run Doctor") {
                        let trimmed = trustPathInput.trimmingCharacters(in: .whitespacesAndNewlines)
                        Task { await store.loadDoctor(cwd: trimmed.isEmpty ? nil : trimmed) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.accent)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(theme.accentWash)
                    .clipShape(RoundedRectangle(cornerRadius: 4))
                }

                if let doc = store.doctorReport, let workerHealth = doc.worker_health, !workerHealth.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(workerHealth) { w in
                            let dotColor: Color = (w.healthy && w.can_answer) ? theme.ok : (w.can_answer ? theme.warn : theme.err)
                            let pctLabel: String = w.total_24h > 0
                                ? String(format: "%.0f%% (%d/%d 24h)", (w.success_rate_24h ?? 0.0) * 100.0, w.ok_24h, w.total_24h)
                                : (w.can_answer ? "ready (0 runs)" : "unreachable")
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    Circle()
                                        .fill(dotColor)
                                        .frame(width: 6, height: 6)
                                    Text(w.id)
                                        .font(mono(10, .semibold))
                                        .foregroundStyle(theme.text)
                                    if let model = w.configured_model, !model.isEmpty {
                                        Text(model)
                                            .font(mono(9))
                                            .foregroundStyle(theme.textDim)
                                            .lineLimit(1)
                                    }
                                    Spacer()
                                    Text(pctLabel)
                                        .font(mono(9.5))
                                        .foregroundStyle(dotColor)
                                        .monospacedDigit()
                                }
                                if let topErr = w.top_error_24h, !topErr.isEmpty {
                                    Text(topErr)
                                        .font(mono(8.5))
                                        .foregroundStyle(theme.err)
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                }
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(theme.card2)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                        }
                    }
                }

                HStack(spacing: 8) {
                    TextField("Workspace directory path", text: $trustPathInput)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                    TextField("fnox profiles", text: $trustProfilesInput)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(10))
                        .frame(width: 140)
                    Button("Trust Path") {
                        let profs = trustProfilesInput.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                        Task { await store.trustWorkspace(path: trustPathInput, profiles: profs) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(theme.ok)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                }

                let workspaces = store.snapshot?.trusted_workspaces ?? []
                ForEach(workspaces.prefix(8)) { ws in
                    HStack(spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(ws.path)
                                .font(mono(10, .medium))
                                .foregroundStyle(theme.text)
                                .lineLimit(1)
                            Text("hash \(ws.project_hash.prefix(8)) · profiles: \(ws.profiles.isEmpty ? "default" : ws.profiles.joined(separator: ", "))")
                                .font(mono(9))
                                .foregroundStyle(theme.textDim)
                        }
                        Spacer()
                        Button("Revoke") {
                            Task { await store.revokeWorkspaceTrust(path: ws.path) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9, .medium))
                        .foregroundStyle(theme.err)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(theme.err.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 4))
                    }
                    .padding(6)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("SQLite, Worktree & MEMORY.md Hygiene")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Toggle("SQLite VACUUM", isOn: $hygieneVacuum)
                        .toggleStyle(.checkbox)
                        .font(mono(9.5))
                    Button("Run Hygiene Sweep") {
                        Task { await store.runHygieneSweep(vacuum: hygieneVacuum) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .semibold))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(theme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                    .disabled(store.isBusyAction)
                }

                if let report = store.hygieneReport {
                    HStack(spacing: 14) {
                        statusPill("Runs Pruned", "\(report.pruned_runs)", theme.text)
                        statusPill("Receipts Pruned", "\(report.pruned_receipts)", theme.text)
                        statusPill("Worktrees", "\(report.pruned_worktrees)", theme.ok)
                        statusPill("Memory Hashes", "\(report.deduped_memory_lines)", theme.accent)
                        statusPill("Vector Index", report.vector_index_status ?? "none", theme.textMuted)
                    }
                } else {
                    Text("Cleans stale git worktrees, enforces run retention, and deduplicates gateway MEMORY.md lines.")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
        }
    }

    // MARK: - Tab 6: Hermes Learning Loop, Anti-Stall & Empirical Chop Eval

    private var learningTab: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Hermes Self-Improving Loop & Cognitive Controls")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Button("Propose From Failures") {
                        Task { await store.proposeHermesFromFailures() }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.text)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 5))

                    Button("Run 20-Prompt Chop Eval") {
                        Task { await store.runChopEval(liveApi: false) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .semibold))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(theme.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                }

                if let hermes = store.hermesSummary {
                    HStack(spacing: 16) {
                        statusPill("FTS5 Recall", "\(hermes.fts_indexed_runs) runs", theme.accent)
                        statusPill("Routing Priors", "\(hermes.priors_count)", theme.text)
                        statusPill("Pending Patches", "\(hermes.pending_proposals)", hermes.pending_proposals > 0 ? theme.warn : theme.ok)
                        statusPill("Applied", "\(hermes.applied_proposals)", theme.ok)
                        statusPill("Stalls Broken", "\(hermes.stalled_runs_detected)", theme.warn)
                    }
                }

                HStack(spacing: 10) {
                    Toggle("Auto-promote DAG", isOn: $autoPromoteDag).toggleStyle(.checkbox).font(mono(9.5))
                    Toggle("Auto-propose fixes", isOn: $hermesAutoPropose).toggleStyle(.checkbox).font(mono(9.5))
                    Toggle("Auto-apply steering", isOn: $hermesAutoApplyPassed).toggleStyle(.checkbox).font(mono(9.5))
                    TextField("Stall s", text: $stallTimeoutText)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(9.5))
                        .frame(width: 56)
                    TextField("Owner channel IDs", text: $ownerChannelIdsText)
                        .textFieldStyle(.roundedBorder)
                        .font(mono(9.5))
                    Button("Save Policy") {
                        let owners = ownerChannelIdsText.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                        Task {
                            await store.updateLearningSettings(
                                autoPromoteDag: autoPromoteDag,
                                hermesAutoPropose: hermesAutoPropose,
                                hermesAutoApplyPassed: hermesAutoApplyPassed,
                                stallTimeoutS: Int(stallTimeoutText) ?? 180,
                                ownerChannelIds: owners.isEmpty ? nil : owners
                            )
                        }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.card)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .background(theme.ok)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))

            if let proposals = store.hermesSummary?.proposals, !proposals.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Skill & Steering Patch Proposals")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    ForEach(proposals.prefix(5)) { prop in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text("\(prop.title) · \(prop.status)")
                                    .font(mono(10, .semibold))
                                    .foregroundStyle(theme.text)
                                Spacer()
                                if prop.status == "pending" {
                                    Button("Approve & Apply") {
                                        Task { await store.approveHermesProposal(id: prop.id) }
                                    }
                                    .buttonStyle(.plain)
                                    .font(mono(9, .semibold))
                                    .foregroundStyle(theme.card)
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 3)
                                    .background(theme.ok)
                                    .clipShape(RoundedRectangle(cornerRadius: 4))

                                    Button("Reject") {
                                        Task { await store.rejectHermesProposal(id: prop.id) }
                                    }
                                    .buttonStyle(.plain)
                                    .font(mono(9, .medium))
                                    .foregroundStyle(theme.err)
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 3)
                                    .background(theme.card)
                                    .clipShape(RoundedRectangle(cornerRadius: 4))
                                }
                            }
                            Text(prop.rationale)
                                .font(mono(9))
                                .foregroundStyle(theme.textDim)
                            Text(prop.diff_text)
                                .font(mono(8.5))
                                .foregroundStyle(theme.textMuted)
                                .lineLimit(3)
                        }
                        .padding(7)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                }
                .padding(12)
                .background(theme.card)
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
            }

            if let chop = store.chopEvalReport {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Empirical Chop Eval (Recommended: \(chop.recommended_default))")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    ForEach(chop.strategies) { m in
                        HStack {
                            Text(m.strategy)
                                .font(mono(10, .semibold))
                                .foregroundStyle(theme.text)
                                .frame(width: 110, alignment: .leading)
                            Text(String(format: "pass %.0f%% · %.0fms · %.0f%% overlap · %d tok",
                                        m.gate_pass_rate * 100, m.avg_makespan_ms, m.path_lease_overlap_rate * 100, m.total_tokens))
                                .font(mono(9.5))
                                .foregroundStyle(theme.textMuted)
                                .monospacedDigit()
                            Spacer()
                        }
                    }
                }
                .padding(12)
                .background(theme.card)
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
            }
        }
    }

    private func statusPill(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(mono(9))
                .foregroundStyle(theme.textDim)
            Text(value)
                .font(mono(10.5, .semibold))
                .foregroundStyle(color)
        }
    }
}
