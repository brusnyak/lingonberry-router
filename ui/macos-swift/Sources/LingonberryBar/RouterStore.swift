import SwiftUI
import Combine
import AppKit
import UserNotifications
import ServiceManagement

enum SetupTab: String, CaseIterable, Identifiable {
    case keys = "Keys"
    case selfConfig = "Self-Config & pi"
    case overnight = "Overnight"
    case vaults = "Vaults"
    case trust = "Trust"
    case learning = "Learning"

    var id: String { rawValue }
}

enum MenuBarLayoutMode: String, CaseIterable, Identifiable {
    case compact = "Compact"
    case classic = "Classic"

    var id: String { rawValue }
}

final class RouterStore: ObservableObject {
    @Published var snapshot: Snapshot?
    @Published var isRouterUp: Bool = false
    @Published var lastError: String?
    @Published var isRefreshing: Bool = false
    @Published var version: VersionResp?

    // UI state kept off @State: the CLT toolchain cannot load SwiftUIMacros.
    @Published var selectedJob: String?
    @Published var expandedSession: String?
    @Published var runLogsById: [String: RunLogResponse] = [:]
    @Published var sessionFilter: String = "all"
    @Published var showTestRuns: Bool = false {
        didSet { if showTestRuns != oldValue { Task { await refreshRunFilter() } } }
    }
    @Published var realRunIDs: Set<String>?
    @Published var adoption: AdoptionResponse?
    @Published var showSetup: Bool = false
    @Published var setupTab: SetupTab = .keys
    let menuBarLayout: MenuBarLayoutMode = .classic
    @Published var rpmCheck: RpmCheckResult?

    // Vaults, Prompts, Trust, Hygiene & Hermes Learning state
    @Published var isPopoverVisible: Bool = false
    @Published var statusHeartbeat: StatusHeartbeat?
    @Published var skillSearchResults: [SkillIndexEntry] = []
    @Published var promptTemplates: [PromptTemplate] = []
    @Published var renderedPromptPreview: RenderedPrompt?
    @Published var hygieneReport: HygieneReport?
    @Published var doctorReport: DoctorResponse?
    @Published var chopEvalReport: ChopEvalReport?
    @Published var latestGraphExport: String?
    @Published var criticalPathSummary: CriticalPathSummary?
    @Published var lastProposalAlertCount: Int = 0
    @Published var briefPreview: BriefResponse?
    @Published var checkReport: CheckReport?
    @Published var launchAtLogin: Bool = {
        if #available(macOS 13.0, *), Bundle.main.bundleIdentifier != nil {
            return SMAppService.mainApp.status == .enabled
        }
        return false
    }()

    // Setup / Keychain / Self-Config / Overnight state
    @Published var discoverData: DiscoverData?
    @Published var selfConfigPlan: SelfConfigPlan?
    @Published var piInstallCmd: String?
    @Published var isBusyAction: Bool = false
    @Published var actionNotice: String?
    @Published var actionError: String?

    private let client = RouterClient()
    private var timer: Timer?
    private let activePollInterval: TimeInterval = 3.0
    // The menu bar count must appear soon after a run starts; the idle poll is a ~150B heartbeat.
    private let idlePollInterval: TimeInterval = 4.0
    private var currentPollInterval: TimeInterval = 3.0
    private var retryCount: Int = 0
    private var isInitialStartup: Bool = true
    private var notifiedTicketIds: Set<String> = []

    func start() {
        Task { await self.refresh() }
        rescheduleTimer(interval: isPopoverVisible ? activePollInterval : idlePollInterval)
    }

    func stop() {
        timer?.invalidate()
        timer = nil
    }

    func setPopoverVisible(_ visible: Bool) {
        isPopoverVisible = visible
        if visible {
            rescheduleTimer(interval: activePollInterval)
            Task { await self.refresh() }
        } else {
            let idle = (snapshot?.workers_live.isEmpty ?? true) && (snapshot?.graph_executions?.allSatisfy { $0.status != "waiting_human" } ?? true)
            rescheduleTimer(interval: idle ? idlePollInterval : activePollInterval)
        }
    }

    private func rescheduleTimer(interval: TimeInterval) {
        if timer != nil && abs(currentPollInterval - interval) < 0.1 {
            return
        }
        currentPollInterval = interval
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
            guard let self = self else { return }
            Task { await self.pollTick() }
        }
    }

    @MainActor
    private func pollTick() async {
        // When the menu bar popover is closed and the router was idle, fetch a ~150B heartbeat
        // instead of the full Snapshot JSON to keep SwiftUI RAM usage well below 30 MB.
        let isHiddenIdle = !isPopoverVisible
            && (statusHeartbeat?.running ?? snapshot?.overview.running ?? 0) == 0
            && (statusHeartbeat?.waiting_checkpoints ?? waitingCheckpoints.count) == 0

        if isHiddenIdle, snapshot != nil {
            do {
                let hb = try await client.statusHeartbeat()
                self.statusHeartbeat = hb
                self.isRouterUp = true
                if hb.running > 0 || hb.waiting_checkpoints > 0 || hb.pending_tickets != pendingTickets.count || hb.pending_proposals != pendingProposals.count {
                    rescheduleTimer(interval: activePollInterval)
                    await refresh()
                } else {
                    rescheduleTimer(interval: idlePollInterval)
                }
                return
            } catch {
                // Fall back to full refresh error handling below.
            }
        }
        await refresh()
    }

    /// Loads the real-run id set (skipped when test runs are shown).
    @MainActor
    func refreshRunFilter() async {
        guard !showTestRuns else { return }
        if let real = try? await client.runs(realOnly: true) {
            realRunIDs = Set(real.map(\.id))
        }
    }

    @MainActor
    func refresh() async {
        guard !isRefreshing else { return }
        isRefreshing = true
        defer { isRefreshing = false }

        do {
            let snap = try await client.snapshot()
            self.snapshot = snap
            self.isRouterUp = true
            self.lastError = nil
            self.retryCount = 0
            self.isInitialStartup = false
            self.notifyNewOvernightTickets(snap.overnight?.tickets ?? [])
            await refreshRunFilter()
            if let a = try? await client.adoption(days: 7) { self.adoption = a }
            let activeOrWaiting = !snap.workers_live.isEmpty || !(snap.graph_executions?.filter { $0.status == "waiting_human" }.isEmpty ?? true)
            let desired = (isPopoverVisible || activeOrWaiting) ? activePollInterval : idlePollInterval
            self.rescheduleTimer(interval: desired)
        } catch {
            let msg = "RouterStore.refresh failed: \(error.localizedDescription)\n"
            FileHandle.standardError.write(msg.data(using: .utf8)!)

            if self.snapshot == nil {
                self.isRouterUp = false
                if self.isInitialStartup {
                    self.retryCount += 1
                    if self.retryCount <= 5 {
                        DispatchQueue.main.asyncAfter(deadline: .now() + 2.0) { [weak self] in
                            guard let self = self else { return }
                            Task { await self.refresh() }
                        }
                    } else {
                        self.lastError = error.localizedDescription
                        self.isInitialStartup = false
                    }
                } else {
                    self.lastError = error.localizedDescription
                }
            } else {
                self.lastError = nil
            }
        }
    }

    @MainActor
    func loadSetupDetails() async {
        do {
            async let d = client.discover()
            async let sc = client.selfConfig()
            async let r = client.readiness()
            async let sk = client.searchSkills(query: "", limit: 20)
            async let pr = client.listPrompts()
            async let doc = client.doctor()
            async let chk = client.checkReport()
            let (disc, plan, readyResp, skillsResp, promptsResp, doctorResp, checkResp) = try await (d, sc, r, sk, pr, doc, chk)
            self.discoverData = disc
            self.selfConfigPlan = plan
            self.piInstallCmd = readyResp.pi_install_cmd
            self.skillSearchResults = skillsResp.results
            self.promptTemplates = promptsResp.prompts
            self.doctorReport = doctorResp
            self.checkReport = checkResp
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func killWorker(pid: Int) async {
        do {
            try await client.killWorker(pid: pid)
            await refresh()
        } catch {
            self.lastError = "Kill failed: \(error.localizedDescription)"
        }
    }

    @MainActor
    func loadRunLog(id: String) async {
        do {
            let logResp = try await client.fetchRunLog(id: id)
            self.runLogsById[id] = logResp
        } catch {
            self.actionError = "Log fetch failed: \(error.localizedDescription)"
        }
    }

    @MainActor
    func applyWorktree(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.applyWorktree(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            await loadRunLog(id: id)
            await refresh()
            self.actionNotice = "Applied isolated worktree changes to repository"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func discardWorktree(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.discardWorktree(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            await loadRunLog(id: id)
            await refresh()
            self.actionNotice = "Discarded isolated worktree"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func runPrompt(
        _ prompt: String,
        worker: String? = nil,
        caller: String? = nil,
        liveApi: Bool = false,
        gate: String? = nil,
        worktree: Bool = false,
        readOnly: Bool = false,
        approve: Bool = false
    ) async -> RunRow? {
        do {
            let run = try await client.run(
                prompt: prompt,
                worker: worker,
                caller: caller,
                liveApi: liveApi,
                gate: gate,
                worktree: worktree,
                readOnly: readOnly,
                approve: approve
            )
            await refresh()
            return run
        } catch {
            self.lastError = "Run failed: \(error.localizedDescription)"
            return nil
        }
    }

    @MainActor
    func toggleCron(_ name: String) async {
        do {
            try await client.toggleJob(name: name)
            await refresh()
        } catch {
            self.lastError = "Toggle failed: \(error.localizedDescription)"
        }
    }

    @MainActor
    func runCronNow(_ name: String) async {
        do {
            try await client.runJobNow(name: name)
            await refresh()
        } catch {
            self.lastError = "Run now failed: \(error.localizedDescription)"
        }
    }

    @MainActor
    func healCron(_ name: String) async {
        do {
            try await client.healJob(name: name)
            await refresh()
        } catch {
            self.lastError = "Heal failed: \(error.localizedDescription)"
        }
    }

    @MainActor
    func rescanAll() async {
        isBusyAction = true
        defer { isBusyAction = false }
        do {
            self.snapshot = try await client.rescan()
            await loadSetupDetails()
            self.actionError = nil
            self.actionNotice = "Rescanned agents, keys, and host jobs"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    // MARK: - Keychain & Providers

    @MainActor
    func addKeychainKey(
        provider: String,
        label: String,
        apiKey: String,
        costTier: String,
        baseUrl: String?,
        model: String?,
        rpmLimit: Int?
    ) async -> Bool {
        isBusyAction = true
        actionError = nil
        actionNotice = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.addKey(
                provider: provider,
                label: label,
                apiKey: apiKey,
                costTier: costTier,
                baseUrl: baseUrl,
                model: model,
                rpmLimit: rpmLimit,
                testFirst: true
            )
            if let snap = resp.snapshot { self.snapshot = snap }
            await loadSetupDetails()
            let count = resp.models?.count ?? 0
            self.actionNotice = "Saved \(resp.slot ?? provider) to Keychain (\(count) models verified)"
            return true
        } catch {
            self.actionError = error.localizedDescription
            return false
        }
    }

    @MainActor
    func testKeySlot(_ slot: String) async {
        isBusyAction = true
        actionError = nil
        actionNotice = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.testKey(slot: slot)
            let count = resp.models?.count ?? 0
            self.actionNotice = "\(slot) reachable (\(count) models)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func deleteKeySlot(_ slot: String) async {
        isBusyAction = true
        actionError = nil
        actionNotice = nil
        defer { isBusyAction = false }
        do {
            if let snap = try await client.deleteKey(slot: slot) {
                self.snapshot = snap
            } else {
                await refresh()
            }
            await loadSetupDetails()
            self.actionNotice = "Removed \(slot) from Keychain"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func resetKeyCooldown(_ name: String) async {
        do {
            try await client.resetKey(name: name)
            await refresh()
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    // MARK: - pi-rust & Self-Config

    @MainActor
    func installPiRust() async {
        isBusyAction = true
        actionError = nil
        actionNotice = "Installing pi-rust via \(piInstallCmd ?? "cargo/brew")…"
        defer { isBusyAction = false }
        do {
            let resp = try await client.installPi()
            if let snap = resp.snapshot { self.snapshot = snap }
            await loadSetupDetails()
            self.actionNotice = "pi-rust installed and wired to loopback proxy"
        } catch {
            self.actionNotice = nil
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func applySelfConfig(targets: [String]) async {
        isBusyAction = true
        actionError = nil
        actionNotice = nil
        defer { isBusyAction = false }
        do {
            let updated = try await client.applySelfConfig(targets: targets)
            self.selfConfigPlan = updated
            self.actionNotice = "Applied \(targets.count) MCP/hook target(s)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func removeSelfConfig() async {
        isBusyAction = true
        actionError = nil
        actionNotice = nil
        defer { isBusyAction = false }
        do {
            let updated = try await client.removeSelfConfig()
            self.selfConfigPlan = updated
            self.actionNotice = "Removed Lingonberry MCP & hook wiring cleanly"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func testBrief(task: String, rerank: Bool = false) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.brief(task: task, rerank: rerank)
            self.briefPreview = resp
            self.actionNotice = resp.abstained
                ? "Abstained (no strong match for task)"
                : "Matched \(resp.hits.count) asset(s)\(resp.reranked ? " via NIM rerank" : "")"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func loadCheckReport(cwd: String? = nil, task: String? = nil, staleDays: Int = 30) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let report = try await client.checkReport(cwd: cwd, task: task, staleDays: staleDays)
            self.checkReport = report
            self.actionNotice = "Checked context: \(report.findings.count) finding(s), \(report.summary.cold_archive_count) archived"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func archiveStaleSkills(_ targets: [String], cwd: String? = nil) async {
        guard !targets.isEmpty else { return }
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let res = try await client.archiveSkills(targets: targets, cwd: cwd)
            self.checkReport = res.report
            let sk = try await client.searchSkills(query: "", limit: 20)
            self.skillSearchResults = sk.results
            self.actionNotice = "Archived \(res.archived.count) skill(s) to cold vault (\(res.skipped.count) skipped)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func restoreArchivedSkill(_ name: String, cwd: String? = nil) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let res = try await client.restoreArchivedSkill(name: name, cwd: cwd)
            self.checkReport = res.report
            let sk = try await client.searchSkills(query: "", limit: 20)
            self.skillSearchResults = sk.results
            self.actionNotice = "Restored '\(res.restored.name)' verbatim"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func setLaunchAtLogin(_ enabled: Bool) {
        guard #available(macOS 13.0, *), Bundle.main.bundleIdentifier != nil else {
            self.actionError = "Launch at Login requires running from Lingonberry Router.app"
            return
        }
        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            self.launchAtLogin = (SMAppService.mainApp.status == .enabled)
            self.actionNotice = self.launchAtLogin ? "Enabled Launch at Login" : "Disabled Launch at Login"
            self.actionError = nil
        } catch {
            self.launchAtLogin = (SMAppService.mainApp.status == .enabled)
            self.actionError = "Launch at Login update failed: \(error.localizedDescription)"
        }
    }

    // MARK: - Overnight Mode

    @MainActor
    func toggleOvernight(enabled: Bool?, budgetUsd: Double?, maxRuns: Int?) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.toggleOvernight(enabled: enabled, budgetUsd: budgetUsd, maxRuns: maxRuns)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Overnight settings updated"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func scanOvernightProposals() async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.scanOvernight()
            if let snap = resp.snapshot {
                self.snapshot = snap
                self.notifyNewOvernightTickets(snap.overnight?.tickets ?? [])
            }
            self.actionNotice = "Scanned repositories for overnight tickets"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func approveTicket(id: String, allowPaid: Bool = false) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.approveTicket(id: id, allowPaid: allowPaid)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Approved ticket \(id) in isolated worktree"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func deferTicket(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.deferTicket(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Deferred ticket \(id)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    // MARK: - Kiro Specs

    @MainActor
    func createSpec(
        title: String,
        goal: String,
        allowedPathGlobs: [String],
        gateCmd: String,
        sandboxTier: String,
        maxBudgetUsd: Double
    ) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.createSpec(
                title: title,
                goal: goal,
                requirementsMd: "WHEN executing spec, THE worker SHALL stay within allowed path globs and pass \(gateCmd).",
                designMd: "Run in isolated git worktree under \(sandboxTier) isolation with serial merge queue.",
                allowedPathGlobs: allowedPathGlobs,
                gateCmd: gateCmd,
                sandboxTier: sandboxTier,
                maxBudgetUsd: maxBudgetUsd
            )
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Drafted Kiro Spec \(resp.spec?.spec_id ?? "")"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func approveSpec(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.approveSpec(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Signed SHA-256 digest for spec \(id)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func runSpec(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.runSpec(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Dispatched approved spec \(id) into sandboxed swarm"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func resumeGraph(graphId: String, executionId: String?, action: String = "approve") async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.resumeGraph(graphId: graphId, executionId: executionId, action: action)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = action == "approve" ? "Approved checkpoint for \(graphId)" : "Aborted checkpoint"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func refreshRpmCheck(provider: String? = nil) async {
        do {
            self.rpmCheck = try await client.checkRpmHeadroom(provider: provider)
        } catch {
            // Best-effort poll; keep snapshot values
        }
    }

    // MARK: - Vaults, Prompts, Workspace Trust, Hygiene & Hermes

    @MainActor
    func searchSkills(query: String) async {
        do {
            let resp = try await client.searchSkills(query: query, limit: 20)
            self.skillSearchResults = resp.results
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func reindexSkills(cwd: String? = nil) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            if let snap = try await client.reindexSkills(cwd: cwd) { self.snapshot = snap }
            let resp = try await client.searchSkills(query: "", limit: 20)
            self.skillSearchResults = resp.results
            self.actionNotice = "Re-indexed \(resp.total_indexed) cold skills"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func saveSkillVaults(paths: [String]) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            if let snap = try await client.saveSkillVaults(paths: paths) { self.snapshot = snap }
            let resp = try await client.searchSkills(query: "", limit: 20)
            self.skillSearchResults = resp.results
            self.actionNotice = "Saved \(paths.count) skill vault path(s)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func renderPrompt(id: String, variables: [String: String]) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            self.renderedPromptPreview = try await client.renderPrompt(id: id, variables: variables)
            self.actionNotice = "Rendered template \(id)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func loadDoctor(cwd: String? = nil) async {
        do {
            self.doctorReport = try await client.doctor(strict: false, cwd: cwd)
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func trustWorkspace(path: String, profiles: [String] = []) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            _ = try await client.trustWorkspace(path: path, profiles: profiles)
            await loadDoctor(cwd: path)
            await refresh()
            self.actionNotice = "Trusted workspace \(path)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func revokeWorkspaceTrust(path: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            if let snap = try await client.revokeWorkspaceTrust(path: path) { self.snapshot = snap }
            await loadDoctor(cwd: path)
            self.actionNotice = "Revoked trust for \(path)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func runHygieneSweep(vacuum: Bool = false) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let report = try await client.runHygiene(vacuum: vacuum)
            self.hygieneReport = report
            await refresh()
            self.actionNotice = "Hygiene complete: pruned \(report.pruned_runs) runs, \(report.pruned_worktrees) worktrees"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func runChopEval(liveApi: Bool = false) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let report = try await client.runChopEval(liveApi: liveApi)
            self.chopEvalReport = report
            self.actionNotice = "Evaluated 20 prompts · recommended default: \(report.recommended_default)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func proposeHermesFromFailures() async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.proposeHermesFromFailures()
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = resp.proposal != nil ? "Drafted Hermes patch proposal \(resp.proposal!.id)" : "No recurring failure signatures yet"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func approveHermesProposal(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.approveHermesProposal(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Applied Hermes guardrail \(id)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func rejectHermesProposal(id: String) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            let resp = try await client.rejectHermesProposal(id: id)
            if let snap = resp.snapshot { self.snapshot = snap }
            self.actionNotice = "Dismissed Hermes proposal \(id)"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func updateLearningSettings(
        autoPromoteDag: Bool? = nil,
        hermesAutoPropose: Bool? = nil,
        hermesAutoApplyPassed: Bool? = nil,
        stallTimeoutS: Int? = nil,
        ownerChannelIds: [String]? = nil
    ) async {
        isBusyAction = true
        actionError = nil
        defer { isBusyAction = false }
        do {
            if let snap = try await client.updateLearningSettings(
                autoPromoteDag: autoPromoteDag,
                hermesAutoPropose: hermesAutoPropose,
                hermesAutoApplyPassed: hermesAutoApplyPassed,
                stallTimeoutS: stallTimeoutS,
                ownerChannelIds: ownerChannelIds
            ) {
                self.snapshot = snap
            }
            self.actionNotice = "Saved cognitive/learning settings"
        } catch {
            self.actionError = error.localizedDescription
        }
    }

    @MainActor
    func quit() async {
        try? await client.shutdown()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
            NSApplication.shared.terminate(nil)
        }
    }

    // MARK: - Notifications (guarded for bundled .app only)

    private func notifyNewOvernightTickets(_ tickets: [OvernightTicket]) {
        guard Bundle.main.bundleIdentifier != nil else { return }
        let pending = tickets.filter { $0.status == "pending_approval" && !notifiedTicketIds.contains($0.id) }
        guard !pending.isEmpty else { return }
        let center = UNUserNotificationCenter.current()
        for t in pending {
            notifiedTicketIds.insert(t.id)
            let content = UNMutableNotificationContent()
            content.title = "Lingonberry Overnight Proposal"
            content.subtitle = t.title
            content.body = "\(t.cost_tier) · ~\(t.estimated_tokens) tok"
            content.categoryIdentifier = "OVERNIGHT_TICKET"
            content.userInfo = ["ticket_id": t.id]
            let req = UNNotificationRequest(identifier: "lb-ticket-\(t.id)", content: content, trigger: nil)
            center.add(req)
        }
    }

    // MARK: - Computed state

    var overview: Overview? { snapshot?.overview }
    var workers: [WorkerStatus] { snapshot?.workers ?? [] }
    var liveWorkers: [LiveWorker] { snapshot?.workers_live ?? [] }
    var sessions: [SessionRow] {
        SessionFiltering.visible(snapshot?.sessions ?? [], realIDs: realRunIDs, showTests: showTestRuns)
    }
    var hiddenTestRunCount: Int { (snapshot?.sessions.count ?? 0) - sessions.count }
    var jobs: [JobRow] { snapshot?.jobs ?? [] }
    var managedJobs: [JobRow] { jobs.filter { !$0.isReadOnly } }
    var discoveredJobs: [JobRow] { jobs.filter { $0.isReadOnly } }
    var cronJobs: [CronJob] { snapshot?.cron_live ?? [] }
    var system: SystemInfo? { snapshot?.system }
    var readiness: ReadinessReport? { snapshot?.readiness }
    var overnight: OvernightSummary? { snapshot?.overnight }
    var watchdog: WatchdogStatus? { snapshot?.watchdog }
    var sandbox: SandboxHealth? { snapshot?.sandbox }
    var swarm: SwarmSummary? { snapshot?.swarm }
    var gateway: GatewayMemorySummary? { snapshot?.gateway }
    var specs: [KiroSpecManifest] { snapshot?.specs ?? [] }
    var graphs: [GraphSpec] { snapshot?.graphs ?? [] }
    var graphExecutions: [GraphExecutionState] { snapshot?.graph_executions ?? [] }
    var waitingCheckpoints: [GraphExecutionState] {
        graphExecutions.filter { $0.status == "waiting_human" }
    }
    var dispatchEvents: [DispatchEvent] { snapshot?.dispatch_events ?? [] }
    var pendingTickets: [OvernightTicket] {
        (overnight?.tickets ?? []).filter { $0.status == "pending_approval" || $0.status == "pending" }
    }
    var hermesSummary: HermesLearningSummary? { snapshot?.hermes }
    var selectionSummary: SelectionSummary? { snapshot?.selection_summary }
    var pendingProposals: [SkillPatchProposal] {
        (hermesSummary?.proposals ?? []).filter { $0.status == "pending" }
    }

    var completedCount: Int { snapshot?.overview.completed_24h ?? 0 }
    var failedCount: Int { snapshot?.overview.failed_24h ?? 0 }
    var runningCount: Int { snapshot?.overview.running ?? 0 }
    var cpuPct: String {
        guard let pct = snapshot?.overview.cpu_pct else { return "--" }
        return String(format: "%.0f%%", pct)
    }
}
