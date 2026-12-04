import SwiftUI
import AppKit

// MARK: - Reactive Theme (follows macOS @Environment(\.colorScheme) dynamically)

struct ThemePalette {
    let isDark: Bool

    init(colorScheme: ColorScheme) {
        self.isDark = (colorScheme == .dark)
    }

    var bg: Color        { isDark ? Color(0x09090B) : Color(0xFAFAFA) }
    var card: Color      { isDark ? Color(0x111114) : Color.white }
    var card2: Color     { isDark ? Color(0x18181B) : Color(0xF4F4F5) }
    var text: Color      { isDark ? Color(0xFAFAFA) : Color(0x09090B) }
    var textMuted: Color { isDark ? Color(0xA1A1AA) : Color(0x52525B) }
    var textDim: Color   { isDark ? Color(0x71717A) : Color(0xA1A1AA) }
    var accent: Color    { isDark ? Color(0x6366F1) : Color(0x4F46E5) }
    var ok: Color        { isDark ? Color(0x34D399) : Color(0x059669) }
    var warn: Color      { isDark ? Color(0xF59E0B) : Color(0xD97706) }
    var err: Color       { isDark ? Color(0xF87171) : Color(0xDC2626) }
    var border: Color     { isDark ? Color.white.opacity(0.09) : Color.black.opacity(0.08) }
    var borderSoft: Color { isDark ? Color.white.opacity(0.05) : Color.black.opacity(0.04) }
    var accentWash: Color { accent.opacity(isDark ? 0.16 : 0.08) }
}

extension Color {
    init(_ hex: UInt) {
        self.init(
            red: Double((hex >> 16) & 0xff) / 255,
            green: Double((hex >> 8) & 0xff) / 255,
            blue: Double(hex & 0xff) / 255
        )
    }
}

func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
    .system(size: size, weight: weight, design: .monospaced)
}

// Snapshot rendering cannot draw ScrollView content, so dev snapshots flatten lists.
enum RenderFlags { static var noScroll = false }

private struct ScrollingStack<Content: View>: View {
    var limit: CGFloat = 180
    @ViewBuilder var content: Content
    var body: some View {
        if RenderFlags.noScroll {
            content
                .frame(height: limit, alignment: .top)
                .clipped()
        } else {
            ScrollView { content }
                .scrollIndicators(.visible)
        }
    }
}

// MARK: - Root

struct PopoverView: View {
    @ObservedObject var store: RouterStore
    var scrolls: Bool = true
    var height: CGFloat = 720
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }
    private var effectiveWidth: CGFloat {
        (store.menuBarLayout == .compact && !store.showSetup) ? 440 : 880
    }
    private var effectiveHeight: CGFloat {
        scrolls && store.menuBarLayout == .compact && !store.showSetup ? 540 : height
    }

    var body: some View {
        VStack(spacing: 0) {
            HeaderView(store: store, showPopOut: true) {
                Task { await store.quit() }
            }
            if store.showSetup {
                if scrolls {
                    ScrollView { SetupPanelView(store: store) }.scrollIndicators(.visible)
                } else {
                    SetupPanelView(store: store)
                }
            } else if scrolls {
                ScrollView { content }.scrollIndicators(.visible)
            } else {
                content
            }
        }
        .frame(width: effectiveWidth, height: effectiveHeight, alignment: .top)
        .background(theme.bg)
        .onAppear { store.setPopoverVisible(true) }
        .onDisappear { store.setPopoverVisible(false) }
    }

    private var content: some View {
        Group {
            if store.menuBarLayout == .compact {
                CompactPopoverBody(store: store)
            } else {
                ClassicDashboardContent(store: store)
            }
        }
    }
}

struct DashboardWindowView: View {
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        VStack(spacing: 0) {
            HeaderView(store: store, showPopOut: false) {
                Task { await store.quit() }
            }
            ScrollView {
                if store.showSetup {
                    SetupPanelView(store: store)
                } else {
                    ClassicDashboardContent(store: store)
                }
            }
            .scrollIndicators(.visible)
        }
        .frame(minWidth: 880, minHeight: 680)
        .background(theme.bg)
        .onAppear {
            NSApp.activate(ignoringOtherApps: true)
            store.setPopoverVisible(true)
        }
    }
}

private struct ClassicDashboardContent: View {
    @ObservedObject var store: RouterStore

    var body: some View {
        VStack(spacing: 12) {
            if let r = store.readiness,
               r.free_keys_count == 0,
               r.paid_keys_count == 0,
               r.agents_count == 0 {
                ReadinessBannerView(readiness: r, store: store)
            }
            StatStripView(store: store)
            GraphView(store: store)
            CardsRowView(store: store)
            if let name = store.selectedJob, let job = store.jobs.first(where: { $0.name == name }) {
                JobDetailView(job: job, store: store, onClose: { store.selectedJob = nil })
            }
            SessionsView(store: store)
        }
        .padding(14)
    }
}

// MARK: - Header

struct HeaderView: View {
    @ObservedObject var store: RouterStore
    var showPopOut: Bool = true
    var onQuit: () -> Void
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.openWindow) private var openWindow

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        HStack(spacing: 8) {
            Text("Lingonberry")
                .font(mono(13.5, .semibold))
                .foregroundStyle(theme.text)
            Text(store.isRouterUp ? "127.0.0.1:8799" : "offline")
                .font(mono(10.5))
                .foregroundStyle(store.isRouterUp ? theme.ok : theme.err)

            if !store.pendingTickets.isEmpty {
                Button(action: {
                    store.setupTab = .overnight
                    store.showSetup = true
                }) {
                    Text("\(store.pendingTickets.count) overnight")
                        .font(mono(9.5, .semibold))
                        .foregroundStyle(theme.card)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(theme.warn)
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .focusable(false)
            }

            if !store.pendingProposals.isEmpty {
                Button(action: {
                    store.setupTab = .learning
                    store.showSetup = true
                }) {
                    Text("\(store.pendingProposals.count) patch")
                        .font(mono(9.5, .semibold))
                        .foregroundStyle(theme.card)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(theme.accent)
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                }
                .buttonStyle(.plain)
                .focusable(false)
                .help("Hermes learned steering/skill patch proposals awaiting review")
            }

            if let error = store.lastError {
                Text(error)
                    .font(mono(8.5))
                    .foregroundStyle(theme.err)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Spacer()

            if showPopOut || store.menuBarLayout != .compact {
                HStack(spacing: 2) {
                    ForEach(MenuBarLayoutMode.allCases) { mode in
                        Button(action: { store.menuBarLayout = mode }) {
                            Text(mode.rawValue)
                                .font(mono(9.5, store.menuBarLayout == mode ? .semibold : .regular))
                                .foregroundStyle(store.menuBarLayout == mode ? theme.text : theme.textMuted)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 3)
                                .background(store.menuBarLayout == mode ? theme.card2 : Color.clear)
                                .clipShape(RoundedRectangle(cornerRadius: 4))
                        }
                        .buttonStyle(.plain)
                        .focusable(false)
                    }
                }
                .padding(2)
                .background(theme.bg)
                .clipShape(RoundedRectangle(cornerRadius: 6))
            }

            if showPopOut {
                Button(action: {
                    NSApp.activate(ignoringOtherApps: true)
                    openWindow(id: "dashboard")
                }) {
                    Image(systemName: "macwindow")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(theme.textMuted)
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusable(false)
                .help("Open full Dashboard window")
            }

            Button(action: {
                store.showSetup.toggle()
            }) {
                HStack(spacing: 4) {
                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: 11, weight: .medium))
                    Text("Setup")
                        .font(mono(10, .medium))
                }
                .foregroundStyle(store.showSetup ? theme.accent : theme.textMuted)
                .padding(.horizontal, 7)
                .frame(height: 24)
                .background(store.showSetup ? theme.accentWash : Color.clear)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)
            .help("Keychain keys, MCP tools & hooks, vaults, and Overnight tickets")

            Button(action: { Task { await store.refresh() } }) {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(theme.textMuted)
                    .frame(width: 24, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)
            .help("Refresh")

            Button(action: onQuit) {
                Text("Quit")
                    .font(mono(10.5, .medium))
                    .foregroundStyle(theme.textMuted)
                    .padding(.horizontal, 6)
                    .frame(height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)
        }
        .padding(.horizontal, 14)
        .frame(height: 42)
        .background(theme.card)
        .overlay(Rectangle().fill(theme.border).frame(height: 1), alignment: .bottom)
    }
}

// MARK: - Readiness Banner

struct ReadinessBannerView: View {
    let readiness: ReadinessReport
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "wrench.and.screwdriver")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(theme.warn)
            Text(readiness.pi_installed
                 ? "Bare minimum mode — add a free NVIDIA NIM / Groq / Google key or start Ollama."
                 : "pi-rust not installed — running built-in mini-harness fallback.")
                .font(mono(10))
                .foregroundStyle(theme.text)
                .lineLimit(1)
            Spacer()
            if !readiness.pi_installed {
                Button(store.isBusyAction ? "Installing…" : "Install pi-rust") {
                    store.setupTab = .selfConfig
                    store.showSetup = true
                    Task { await store.installPiRust() }
                }
                .buttonStyle(.plain)
                .font(mono(9.5, .semibold))
                .foregroundStyle(theme.card)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(theme.accent)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .disabled(store.isBusyAction)
            } else {
                Button("Add Key") {
                    store.setupTab = .keys
                    store.showSetup = true
                }
                .buttonStyle(.plain)
                .font(mono(9.5, .semibold))
                .foregroundStyle(theme.card)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(theme.accent)
                .clipShape(RoundedRectangle(cornerRadius: 6))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(theme.warn.opacity(0.10))
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(theme.warn.opacity(0.35)))
    }
}

// MARK: - Stats

struct StatStripView: View {
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        HStack(spacing: 0) {
            cell("Running", "\(store.runningCount)/\(store.watchdog?.max_concurrent_workers ?? 6)", store.runningCount > 0 ? theme.ok : theme.text)
            divider
            cell("RAM · Disk", store.watchdogSummary, store.watchdog?.paused_reason != nil ? theme.err : theme.text)
            divider
            cell("Sandbox", store.sandbox?.default_local_tier ?? "seatbelt", theme.ok)
            divider
            cell("5h Burst", store.burstSummary, theme.text)
            divider
            cell("Success", store.successPct, theme.ok)
        }
        .padding(.vertical, 10)
        .background(theme.card)
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
    }

    private var divider: some View {
        Rectangle().fill(theme.borderSoft).frame(width: 1, height: 28)
    }

    private func cell(_ label: String, _ value: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label)
                .font(mono(10))
                .foregroundStyle(theme.textMuted)
            Text(value)
                .font(mono(18, .semibold))
                .monospacedDigit()
                .foregroundStyle(color)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
    }
}

// MARK: - Graph (collapsed strip when idle; true Caller -> Router -> Worker when active)

struct GraphView: View {
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    /// One colour per caller: the caller, both of its lines and its workers match.
    private func callerColor(_ index: Int) -> Color {
        let palette: [UInt] = [0x10B981, 0xF59E0B, 0x3B82F6, 0xEC4899, 0xA855F7]
        return Color(palette[index % palette.count])
    }

    private var activeRows: [LiveWorker] {
        store.liveWorkers
    }

    private var isIdle: Bool {
        activeRows.isEmpty
    }

    var body: some View {
        if isIdle {
            // Compact idle bar — frees space for providers, jobs, and scannable sessions.
            HStack(spacing: 8) {
                Circle()
                    .fill(store.isRouterUp ? theme.ok : theme.err)
                    .frame(width: 6, height: 6)
                Text("Orchestration")
                    .font(mono(10.5, .semibold))
                    .foregroundStyle(theme.textMuted)
                Text("Router idle · ready for dispatch")
                    .font(mono(10))
                    .foregroundStyle(theme.textDim)
                Spacer()
                if let r = store.readiness {
                    Text("\(r.agents_count) agents · \(r.free_keys_count) free keys · \(store.specs.count) specs")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
        } else {
            // Grouped by caller so lines of one caller stay together.
            let visibleRows = Array(activeRows.prefix(5)).sorted { ($0.caller ?? "unknown") < ($1.caller ?? "unknown") }
            let panelHeight: CGFloat = max(132, CGFloat(visibleRows.count) * 52 + 24)
            let callers: [String] = {
                var seen: [String] = []
                for w in visibleRows {
                    let c = w.caller ?? "unknown"
                    if !seen.contains(c) { seen.append(c) }
                }
                return seen
            }()

            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text("Orchestration")
                        .font(mono(11, .semibold))
                        .foregroundStyle(theme.textMuted)
                    Spacer()
                    Text("\(activeRows.count) running")
                        .font(mono(10.5, .medium))
                        .foregroundStyle(theme.ok)
                }

                TimelineView(.periodic(from: .now, by: 1)) { ctx in
                    let now = ctx.date.timeIntervalSince1970
                    GeometryReader { geo in
                        let w = geo.size.width
                        let h = geo.size.height
                        let centerX = w * 0.5
                        let midY = h * 0.5
                        let routerHalfW: CGFloat = 52
                        // Columns scale with the panel; lines start and end at the pill edges.
                        let pad: CGFloat = 12
                        let columnW = min(230, w * 0.34)
                        let leftAnchorX = pad + columnW
                        let rightAnchorX = w - pad - columnW

                        ZStack {
                            RoundedRectangle(cornerRadius: 12)
                                .fill(theme.card)
                            RoundedRectangle(cornerRadius: 12)
                                .stroke(theme.border, lineWidth: 1)

                            // Caller -> Router Bezier curves
                            ForEach(Array(callers.enumerated()), id: \.offset) { i, _ in
                                let y = h * CGFloat(i + 1) / CGFloat(callers.count + 1)
                                let start = CGPoint(x: leftAnchorX, y: y)
                                let end = CGPoint(x: centerX - routerHalfW, y: midY)
                                Path { p in
                                    p.move(to: start)
                                    let dx = (end.x - start.x) * 0.5
                                    p.addCurve(
                                        to: end,
                                        control1: CGPoint(x: start.x + dx, y: start.y),
                                        control2: CGPoint(x: end.x - dx, y: end.y)
                                    )
                                }
                                .stroke(callerColor(i).opacity(0.55), lineWidth: 2)
                            }

                            // Router -> Worker Bezier curves
                            ForEach(Array(visibleRows.enumerated()), id: \.element.id) { i, worker in
                                let y = h * CGFloat(i + 1) / CGFloat(visibleRows.count + 1)
                                let start = CGPoint(x: centerX + routerHalfW, y: midY)
                                let end = CGPoint(x: rightAnchorX, y: y)
                                let col = callerColor(callers.firstIndex(of: worker.caller ?? "unknown") ?? 0)
                                Path { p in
                                    p.move(to: start)
                                    let dx = (end.x - start.x) * 0.5
                                    p.addCurve(
                                        to: end,
                                        control1: CGPoint(x: start.x + dx, y: start.y),
                                        control2: CGPoint(x: end.x - dx, y: end.y)
                                    )
                                }
                                .stroke(col.opacity(0.55), lineWidth: 2.5)
                            }

                            // Caller pills
                            ForEach(Array(callers.enumerated()), id: \.offset) { i, caller in
                                let y = h * CGFloat(i + 1) / CGFloat(callers.count + 1)
                                let parts = caller.split(separator: ":", maxSplits: 1).map(String.init)
                                GraphNodeView(
                                    label: parts.first ?? caller,
                                    subtitle: parts.count > 1 ? parts[1] : nil,
                                    icon: callerIcon(caller),
                                    color: callerColor(i),
                                    theme: theme,
                                    maxWidth: columnW
                                )
                                .frame(width: columnW, alignment: .trailing)
                                .position(x: pad + columnW / 2, y: y)
                            }

                            // Worker pills with live elapsed + stop action
                            ForEach(Array(visibleRows.enumerated()), id: \.element.id) { i, worker in
                                let y = h * CGFloat(i + 1) / CGFloat(visibleRows.count + 1)
                                let liveS = max(worker.elapsed_s, max(0, now - worker.started))
                                let col = callerColor(callers.firstIndex(of: worker.caller ?? "unknown") ?? 0)
                                let subtitleParts = [worker.model, worker.key]
                                    .compactMap { $0 }
                                    .filter { !$0.isEmpty }
                                    .joined(separator: " · ")
                                let subtitle = subtitleParts.isEmpty ? String(format: "%.0fs", liveS) : "\(subtitleParts) · \(String(format: "%.0fs", liveS))"
                                HStack(spacing: 5) {
                                    GraphNodeView(
                                        label: worker.worker,
                                        subtitle: subtitle,
                                        icon: workerIcon(worker.worker),
                                        color: col,
                                        theme: theme,
                                        maxWidth: max(columnW - 22, 120)
                                    )
                                    Button(action: { Task { await store.killWorker(pid: worker.pid) } }) {
                                        Image(systemName: "xmark.circle.fill")
                                            .font(.system(size: 13))
                                            .foregroundStyle(theme.textDim)
                                    }
                                    .buttonStyle(.plain)
                                    .focusable(false)
                                    .help("Stop worker run")
                                }
                                .frame(width: columnW, alignment: .leading)
                                .clipped()
                                .position(x: w - pad - columnW / 2, y: y)
                            }

                            // Center Router badge
                            VStack(spacing: 3) {
                                ZStack {
                                    RoundedRectangle(cornerRadius: 11)
                                        .fill(theme.accent.opacity(0.15))
                                    RoundedRectangle(cornerRadius: 11)
                                        .stroke(theme.accent, lineWidth: 1.5)
                                    Image(systemName: "network")
                                        .font(.system(size: 18, weight: .medium))
                                        .foregroundStyle(theme.accent)
                                }
                                .frame(width: 46, height: 46)
                                Text("Router")
                                    .font(mono(11, .semibold))
                                    .foregroundStyle(theme.text)
                            }
                            .fixedSize()
                            .position(x: centerX, y: midY)
                        }
                    }
                    .frame(height: panelHeight)
                }
            }
            .padding(12)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
        }
    }

    private func callerIcon(_ name: String) -> String {
        let lower = name.lowercased()
        if lower.contains("claude") { return "sparkles" }
        if lower.contains("codex") { return "hexagon.fill" }
        if lower.contains("opencode") { return "arrow.triangle.branch" }
        if lower.contains("omp") { return "terminal.fill" }
        if lower.contains("menubar") { return "menubar.rectangle" }
        if lower.contains("overnight") { return "moon.stars.fill" }
        return "terminal"
    }

    private func workerIcon(_ name: String) -> String {
        let lower = name.lowercased()
        if lower.hasPrefix("pi:") { return "cpu" }
        if lower.contains("nim") { return "cube.fill" }
        if lower.contains("google") { return "sparkles" }
        if lower.contains("groq") { return "bolt.fill" }
        if lower.contains("openrouter") { return "arrow.triangle.branch" }
        return "cpu"
    }
}

struct GraphNodeView: View {
    let label: String
    let subtitle: String?
    let icon: String
    let color: Color
    let theme: ThemePalette
    var maxWidth: CGFloat = 220

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: icon)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(color)
            Text(label)
                .font(mono(10, .medium))
                .foregroundStyle(theme.text)
                .lineLimit(1)
                .truncationMode(.middle)
                .layoutPriority(1)
            if let subtitle = subtitle {
                Text(subtitle)
                    .font(mono(9.5))
                    .foregroundStyle(theme.textDim)
                    .monospacedDigit()
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 6)
        .frame(maxWidth: maxWidth, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 8)
                .fill(color.opacity(0.12))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(color.opacity(0.45), lineWidth: 1))
        )
    }
}

// MARK: - Cards Row (hides WorkersCard when idle)

struct CardsRowView: View {
    @ObservedObject var store: RouterStore
    private let cardHeight: CGFloat = 256

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            if !store.liveWorkers.isEmpty {
                WorkersCard(store: store).frame(maxWidth: .infinity, maxHeight: cardHeight)
            }
            ProvidersCard(store: store).frame(maxWidth: .infinity, maxHeight: cardHeight)
            JobsCard(store: store).frame(maxWidth: .infinity, maxHeight: cardHeight)
        }
        .frame(height: cardHeight)
    }
}

private struct CardShell<Content: View>: View {
    let title: String
    let meta: String
    @ViewBuilder var content: Content
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title)
                    .font(mono(11, .semibold))
                    .foregroundStyle(theme.textMuted)
                Spacer()
                Text(meta)
                    .font(mono(9.5))
                    .foregroundStyle(theme.textDim)
            }
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .padding(12)
        .background(theme.card)
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
    }
}

struct WorkersCard: View {
    @ObservedObject var store: RouterStore
    var body: some View {
        CardShell(title: "Active Workers", meta: "\(store.liveWorkers.count) live") {
            ScrollingStack {
                LazyVStack(spacing: 5) {
                    ForEach(store.liveWorkers) { worker in
                        WorkerRow(worker: worker) {
                            Task { await store.killWorker(pid: worker.pid) }
                        }
                    }
                }
            }
        }
    }
}

struct WorkerRow: View {
    let worker: LiveWorker
    var onKill: () -> Void
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let liveS = max(worker.elapsed_s, max(0, ctx.date.timeIntervalSince1970 - worker.started))
            HStack(spacing: 7) {
                Circle().fill(theme.ok).frame(width: 5, height: 5)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(worker.worker)
                            .font(mono(10.5, .medium))
                            .foregroundStyle(theme.text)
                            .lineLimit(1)
                        if let model = worker.model, !model.isEmpty {
                            Text(model)
                                .font(mono(9, .medium))
                                .foregroundStyle(theme.accent)
                                .lineLimit(1)
                        }
                        if let provider = worker.provider, !provider.isEmpty {
                            Text(provider.uppercased())
                                .font(mono(8.5, .medium))
                                .foregroundStyle(theme.textDim)
                                .padding(.horizontal, 4)
                                .padding(.vertical, 1)
                                .background(theme.card)
                                .clipShape(RoundedRectangle(cornerRadius: 3))
                        }
                        if let key = worker.key, !key.isEmpty {
                            Text(key)
                                .font(mono(8.5))
                                .foregroundStyle(theme.textDim)
                                .lineLimit(1)
                        }
                    }
                    Text(worker.task)
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                Spacer(minLength: 4)
                Text(String(format: "%.0fs", liveS))
                    .font(mono(9.5))
                    .foregroundStyle(theme.textDim)
                    .monospacedDigit()
                Button(action: onKill) {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(theme.textDim)
                }
                .buttonStyle(.plain)
                .focusable(false)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(theme.card2)
            .clipShape(RoundedRectangle(cornerRadius: 7))
        }
    }
}

struct ProvidersCard: View {
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        CardShell(title: "Providers & Keys", meta: "\(store.workers.count) keys") {
            ScrollingStack {
                LazyVStack(spacing: 5) {
                    if store.workers.isEmpty {
                        Text("No keys configured — open Setup → Keys")
                            .font(mono(10))
                            .foregroundStyle(theme.textDim)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        ForEach(grouped, id: \.name) { group in
                            VStack(alignment: .leading, spacing: 3) {
                                Text(group.name)
                                    .font(mono(9.5, .medium))
                                    .foregroundStyle(theme.textDim)
                                    .padding(.top, 2)
                                ForEach(group.keys) { key in
                                    let isHealthy = key.healthy ?? !key.isCooling
                                    let dotColor = key.isCooling ? theme.warn : (isHealthy ? theme.ok : theme.err)
                                    HStack(spacing: 6) {
                                        Circle()
                                            .fill(dotColor)
                                            .frame(width: 5, height: 5)
                                        Text(key.name)
                                            .font(mono(10))
                                            .foregroundStyle(theme.text)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                        if key.cost_tier == "metered_paid" {
                                            Text("paid")
                                                .font(mono(8.5, .medium))
                                                .foregroundStyle(theme.warn)
                                        }
                                        Spacer(minLength: 4)
                                        if let rate = key.success_rate_24h, key.calls_24h > 0 {
                                            let pct = Int((rate * 100.0).rounded())
                                            Text("\(pct)%")
                                                .font(mono(9, .medium))
                                                .monospacedDigit()
                                                .foregroundStyle(pct >= 80 ? theme.ok : (pct >= 50 ? theme.warn : theme.err))
                                        }
                                        Text(key.isCooling ? "\(key.cooling_remaining_s)s" : (key.inflight > 0 ? "\(key.inflight) live" : (key.healthy == false ? "down" : key.status)))
                                            .font(mono(9.5))
                                            .foregroundStyle(key.isCooling ? theme.warn : (key.healthy == false ? theme.err : theme.textDim))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    private struct Group { let name: String; let keys: [WorkerStatus] }

    private var grouped: [Group] {
        let labels = [
            "nim": "NVIDIA NIM",
            "groq": "Groq",
            "google": "Google AI",
            "openrouter": "OpenRouter",
            "ollama": "Ollama (Local)",
            "openai": "OpenAI (Paid)",
            "anthropic": "Anthropic (Paid)",
        ]
        var order: [String] = []
        var buckets: [String: [WorkerStatus]] = [:]
        for w in store.workers {
            let id = w.provider ?? "other"
            if buckets[id] == nil { order.append(id) }
            buckets[id, default: []].append(w)
        }
        return order.map { Group(name: labels[$0] ?? $0, keys: buckets[$0] ?? []) }
    }
}

struct JobsCard: View {
    @ObservedObject var store: RouterStore
    @ViewState private var showHostJobs: Bool = false
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        CardShell(title: "Jobs", meta: "\(store.managedJobs.count) managed · \(store.discoveredJobs.count) host") {
            ScrollingStack(limit: 204) {
                LazyVStack(alignment: .leading, spacing: 5) {
                    if !store.managedJobs.isEmpty {
                        Text("Managed by Lingonberry")
                            .font(mono(9, .semibold))
                            .foregroundStyle(theme.textDim)
                        ForEach(store.managedJobs) { job in
                            JobRowView(
                                job: job,
                                selected: store.selectedJob == job.name,
                                onSelect: {
                                    store.selectedJob = (store.selectedJob == job.name) ? nil : job.name
                                }
                            )
                        }
                    }

                    if !store.discoveredJobs.isEmpty {
                        Button(action: { showHostJobs.toggle() }) {
                            HStack(spacing: 5) {
                                Image(systemName: showHostJobs ? "chevron.down" : "chevron.right")
                                    .font(.system(size: 8.5, weight: .semibold))
                                Text(showHostJobs
                                     ? "Hide Host LaunchAgents (\(store.discoveredJobs.count))"
                                     : "Show Host LaunchAgents (\(store.discoveredJobs.count))")
                                    .font(mono(9, .semibold))
                                Spacer()
                            }
                            .foregroundStyle(theme.textMuted)
                            .padding(.top, store.managedJobs.isEmpty ? 0 : 4)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .focusable(false)

                        if showHostJobs {
                            ForEach(store.discoveredJobs) { job in
                                JobRowView(
                                    job: job,
                                    selected: store.selectedJob == job.name,
                                    onSelect: {
                                        store.selectedJob = (store.selectedJob == job.name) ? nil : job.name
                                    }
                                )
                            }
                        }
                    }

                    if store.jobs.isEmpty {
                        Text("No scheduled jobs")
                            .font(mono(10.5))
                            .foregroundStyle(theme.textDim)
                    }
                }
                .padding(.bottom, 4)
            }
        }
    }
}

struct JobRowView: View {
    let job: JobRow
    let selected: Bool
    var onSelect: () -> Void
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        Button(action: onSelect) {
            HStack(spacing: 7) {
                Circle()
                    .fill(job.isReadOnly ? theme.textDim : (job.paused == true ? theme.textDim : (job.health == "healthy" ? theme.ok : theme.warn)))
                    .frame(width: 5, height: 5)
                VStack(alignment: .leading, spacing: 2) {
                    Text(job.name)
                        .font(mono(10.5, .medium))
                        .foregroundStyle(theme.text)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    HStack(spacing: 6) {
                        Text(job.isReadOnly ? "\(job.source ?? "host") · read-only" : job.nextRun)
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                        if let rc = job.rc, rc != 0 {
                            Text("rc \(rc)")
                                .font(mono(9.5))
                                .foregroundStyle(theme.err)
                        }
                    }
                }
                Spacer(minLength: 4)
                Image(systemName: "chevron.right")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(selected ? theme.accent : theme.textDim)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(selected ? theme.accentWash : theme.card2)
            .clipShape(RoundedRectangle(cornerRadius: 7))
            .overlay(
                RoundedRectangle(cornerRadius: 7)
                    .stroke(selected ? theme.accent.opacity(0.5) : .clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
    }
}

// MARK: - Job detail

struct JobDetailView: View {
    let job: JobRow
    @ObservedObject var store: RouterStore
    var onClose: () -> Void
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text(job.name)
                    .font(mono(12, .semibold))
                    .foregroundStyle(theme.text)
                    .lineLimit(1)
                Text(job.isReadOnly ? "read-only host" : (job.paused == true ? "paused" : (job.health ?? "unknown")))
                    .font(mono(9.5, .medium))
                    .foregroundStyle(job.isReadOnly ? theme.textMuted : (job.paused == true ? theme.textDim : (job.health == "healthy" ? theme.ok : theme.warn)))
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(theme.card2)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                Spacer()
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(theme.textMuted)
                        .frame(width: 22, height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .focusable(false)
            }

            HStack(alignment: .top, spacing: 18) {
                field("Source", job.source ?? "—")
                field("Schedule", job.schedule ?? "—")
                field("Next run", job.nextRun)
                field("Last run", job.lastRun)
                field("Exit", job.rc.map { "\($0)" } ?? "—")
            }

            VStack(alignment: .leading, spacing: 3) {
                Text("Command")
                    .font(mono(9.5))
                    .foregroundStyle(theme.textDim)
                Text(job.command ?? job.prompt ?? "—")
                    .font(mono(10.5))
                    .foregroundStyle(theme.text)
                    .textSelection(.enabled)
                    .lineLimit(2)
            }

            if let logs = job.log_tail, !logs.isEmpty {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Log tail")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                    ForEach(Array(logs.prefix(4).enumerated()), id: \.offset) { _, line in
                        Text(line)
                            .font(mono(10))
                            .foregroundStyle(theme.textMuted)
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                    }
                }
            }

            if let err = job.last_error, !err.isEmpty {
                Text(err)
                    .font(mono(10))
                    .foregroundStyle(theme.err)
                    .lineLimit(2)
            }

            if !job.isReadOnly {
                HStack(spacing: 8) {
                    action(job.paused == true ? "Resume" : "Pause") {
                        Task { await store.toggleCron(job.name) }
                    }
                    action("Run now", emphasis: true) {
                        Task { await store.runCronNow(job.name) }
                    }
                    if job.health != "healthy" {
                        action("Heal") {
                            Task { await store.healCron(job.name) }
                        }
                    }
                    Spacer()
                }
            } else {
                Text("Monitored read-only from host OS scheduler; Lingonberry never triggers host jobs automatically.")
                    .font(mono(9.5))
                    .foregroundStyle(theme.textDim)
            }
        }
        .padding(14)
        .background(theme.card)
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.accent.opacity(0.35)))
    }

    private func field(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(mono(9.5))
                .foregroundStyle(theme.textDim)
            Text(value)
                .font(mono(10.5, .medium))
                .foregroundStyle(theme.text)
        }
    }

    private func action(_ title: String, emphasis: Bool = false, _ run: @escaping () -> Void) -> some View {
        Button(action: run) {
            Text(title)
                .font(mono(10.5, .medium))
                .foregroundStyle(emphasis ? theme.card : theme.text)
                .padding(.horizontal, 10)
                .frame(height: 26)
                .background(emphasis ? theme.accent : theme.card2)
                .clipShape(RoundedRectangle(cornerRadius: 7))
                .overlay(RoundedRectangle(cornerRadius: 7).stroke(emphasis ? .clear : theme.border))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
    }
}

// MARK: - Sessions (ADHD-friendly: crisp 2-line scan row + progressive disclosure detail)

struct SessionsView: View {
    @ObservedObject var store: RouterStore
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }
    private var filter: String { store.sessionFilter }
    private var expanded: String? { store.expandedSession }

    private var visible: [SessionRow] {
        let all = store.sessions
        switch filter {
        case "running": return all.filter { $0.state == "running" || $0.state == "leased" }
        case "blocked": return all.filter { $0.state == "blocked" || $0.state == "failed" || $0.state == "escalated" || $0.state == "killed" }
        case "done": return all.filter { $0.state == "done" || $0.state == "unverified" }
        default: return all
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("Sessions")
                    .font(mono(11, .semibold))
                    .foregroundStyle(theme.textMuted)
                Spacer()
                tab("all", store.sessions.count)
                tab("running", store.sessions.filter { $0.state == "running" || $0.state == "leased" }.count)
                tab("blocked", store.sessions.filter { $0.state == "blocked" || $0.state == "failed" || $0.state == "escalated" || $0.state == "killed" }.count)
                tab("done", store.sessions.filter { $0.state == "done" || $0.state == "unverified" }.count)
            }

            VStack(spacing: 6) {
                ForEach(Array(visible.prefix(expanded == nil ? 8 : 20))) { session in
                    let livePid = store.liveWorkers.first(where: { $0.run_id == session.id })?.pid
                    SessionRowView(
                        session: session,
                        store: store,
                        livePid: livePid,
                        expanded: store.expandedSession == session.id,
                        onToggle: {
                            let willExpand = (store.expandedSession != session.id)
                            store.expandedSession = willExpand ? session.id : nil
                            if willExpand {
                                Task { await store.loadRunLog(id: session.id) }
                            }
                        }
                    )
                }
                if visible.isEmpty {
                    Text("No sessions in this state")
                        .font(mono(10.5))
                        .foregroundStyle(theme.textDim)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .padding(12)
        .background(theme.card)
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(theme.border))
    }

    private func tab(_ id: String, _ count: Int) -> some View {
        Button(action: { store.sessionFilter = id }) {
            Text("\(id) \(count)")
                .font(mono(10, filter == id ? .medium : .regular))
                .monospacedDigit()
                .foregroundStyle(filter == id ? theme.text : theme.textDim)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(filter == id ? theme.card2 : .clear)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusable(false)
    }
}

struct SessionRowView: View {
    let session: SessionRow
    @ObservedObject var store: RouterStore
    let livePid: Int?
    let expanded: Bool
    var onToggle: () -> Void

    @ViewState private var showPipeline: Bool = false
    @ViewState private var copiedOutput: Bool = false
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }

    private var isActive: Bool {
        session.state == "running" || session.state == "leased"
    }

    private var stateColor: Color {
        switch session.state {
        case "done": return theme.ok
        case "unverified", "running", "leased": return theme.warn
        case "killed": return theme.textMuted
        default: return theme.err
        }
    }

    private var summaryLine: String {
        if let reason = session.reason, !reason.isEmpty, session.state != "done" {
            return reason
        }
        return session.prompt
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Button(action: onToggle) {
                HStack(spacing: 7) {
                    Circle().fill(stateColor).frame(width: 5, height: 5)
                    HStack(spacing: 6) {
                        Text(session.worker)
                            .font(mono(10.5, .medium))
                            .foregroundStyle(theme.text)
                            .lineLimit(1)
                        if let model = session.model, !model.isEmpty {
                            Text(model)
                                .font(mono(9, .medium))
                                .foregroundStyle(theme.accent)
                                .lineLimit(1)
                        }
                        if let provider = session.provider, !provider.isEmpty {
                            Text(provider.uppercased())
                                .font(mono(8.5, .medium))
                                .foregroundStyle(theme.textDim)
                                .padding(.horizontal, 4)
                                .padding(.vertical, 1)
                                .background(theme.card)
                                .clipShape(RoundedRectangle(cornerRadius: 3))
                        }
                    }
                    if let key = session.key {
                        Text(key)
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                            .lineLimit(1)
                    }
                    if let mode = session.cognitive_mode, !mode.isEmpty {
                        Text("· \(mode)")
                            .font(mono(9, .medium))
                            .foregroundStyle(theme.textMuted)
                            .lineLimit(1)
                    }
                    if let stalls = session.stall_count, stalls > 0 {
                        Text("· \(stalls) stall")
                            .font(mono(9, .semibold))
                            .foregroundStyle(theme.warn)
                    }
                    if let caller = session.caller, !caller.isEmpty {
                        Text("← \(caller)")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 6)

                    if let gate = session.gate_status, gate != "not_run" {
                        Image(systemName: gate == "passed" ? "checkmark.shield.fill" : "xmark.shield.fill")
                            .font(.system(size: 10))
                            .foregroundStyle(gate == "passed" ? theme.ok : theme.err)
                            .help("Gate: \(gate)")
                    }

                    Text(session.state)
                        .font(mono(9.5))
                        .foregroundStyle(stateColor)

                    if isActive, let pid = livePid, pid > 0 {
                        Button("Kill") {
                            Task { await store.killWorker(pid: pid) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9, .semibold))
                        .foregroundStyle(theme.err)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(theme.err.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 4))
                        .focusable(false)
                        .help("Kill live worker and process group")
                    }

                    if isActive {
                        TimelineView(.periodic(from: .now, by: 1)) { ctx in
                            let liveS = max(session.duration_s, max(0, ctx.date.timeIntervalSince1970 - session.ts))
                            Text(String(format: "%.0fs", liveS))
                                .font(mono(9.5))
                                .foregroundStyle(theme.warn)
                                .monospacedDigit()
                        }
                    } else {
                        Text(String(format: "%.1fs", session.duration_s))
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                            .monospacedDigit()
                    }

                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(expanded ? theme.accent : theme.textDim)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .focusable(false)

            Text(summaryLine)
                .font(mono(10.5))
                .foregroundStyle((session.state == "done" || session.state == "unverified") ? theme.text.opacity(0.88) : stateColor.opacity(0.92))
                .lineLimit(expanded ? 4 : 1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)

            if expanded {
                detail
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(theme.card2)
        .clipShape(RoundedRectangle(cornerRadius: 8))
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(expanded ? theme.accent.opacity(0.45) : .clear)
        )
    }

    private var detail: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                if let cooked = session.cooked {
                    tag("skill", cooked.selected_skill)
                    tag("gate", session.gate_status ?? cooked.gate_policy)
                } else if let gate = session.gate_status {
                    tag("gate", gate)
                }
                if let model = session.model, !model.isEmpty {
                    tag("model", model)
                }
                if let provider = session.provider, !provider.isEmpty {
                    tag("provider", provider.uppercased())
                }
                if let tier = session.cost_tier {
                    tag("tier", tier)
                }
                if let sb = session.sandbox_tier {
                    tag("sandbox", sb)
                }
                if let esc = session.escalation_from {
                    tag("escalated", esc)
                }
                if let hits = session.recall_hits, !hits.isEmpty {
                    tag("recall", "\(hits.count) hits")
                }
                keyValue("tokens", "\(session.tokens_in ?? 0)/\(session.tokens_out ?? 0)")
                if let rid = session.receipt_id {
                    keyValue("receipt", String(rid.prefix(8)))
                }
                if let fc = session.failure_class, !fc.isEmpty {
                    tag("class", fc)
                }
                if let wts = (store.runLogsById[session.id]?.worktree_status ?? session.worktree_status), !wts.isEmpty {
                    tag("worktree", wts)
                }
                Spacer()
            }

            let logResp = store.runLogsById[session.id]
            let wtStatus = logResp?.worktree_status ?? session.worktree_status
            let wtPath = logResp?.worktree_path ?? session.worktree_path
            let canReviewWorktree = (wtPath != nil && !(wtPath?.isEmpty ?? true))
                && wtStatus != "applied"
                && wtStatus != "discarded"

            if canReviewWorktree || (isActive && livePid != nil) {
                HStack(spacing: 8) {
                    if isActive, let pid = livePid, pid > 0 {
                        Button("Kill Run") {
                            Task { await store.killWorker(pid: pid) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9.5, .semibold))
                        .foregroundStyle(theme.card)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(theme.err)
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                    }
                    if canReviewWorktree {
                        Button("Apply Worktree") {
                            Task { await store.applyWorktree(id: session.id) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9.5, .semibold))
                        .foregroundStyle(theme.card)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(theme.ok)
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                        .disabled(store.isBusyAction)

                        Button("Discard Worktree") {
                            Task { await store.discardWorktree(id: session.id) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9.5, .medium))
                        .foregroundStyle(theme.err)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(theme.err.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 5))
                        .disabled(store.isBusyAction)
                    }
                    Button("Refresh Log") {
                        Task { await store.loadRunLog(id: session.id) }
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.textMuted)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(theme.card)
                    .clipShape(RoundedRectangle(cornerRadius: 5))
                    Spacer()
                }
            }

            if let output = session.output, !output.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("Output")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                        Spacer()
                        Button(copiedOutput ? "Copied" : "Copy") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(output, forType: .string)
                            copiedOutput = true
                            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                                copiedOutput = false
                            }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9.5, .medium))
                        .foregroundStyle(copiedOutput ? theme.ok : theme.accent)
                    }
                    Text(output)
                        .font(mono(10))
                        .foregroundStyle(theme.text)
                        .lineLimit(14)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(8)
                        .background(theme.card)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                }
            } else if let reason = session.reason, !reason.isEmpty {
                Text(reason)
                    .font(mono(10))
                    .foregroundStyle(theme.err)
                    .textSelection(.enabled)
            } else {
                Text("No worker output recorded")
                    .font(mono(9.5))
                    .foregroundStyle(theme.textDim)
            }

            if let logResp = logResp {
                if !logResp.changed_files.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Changed files (\(logResp.changed_files.count))")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                        Text(logResp.changed_files.prefix(10).joined(separator: "\n"))
                            .font(mono(9.5))
                            .foregroundStyle(theme.textMuted)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(6)
                            .background(theme.card)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                    }
                }
                if !logResp.log.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        HStack {
                            Text("Session log tail")
                                .font(mono(9.5))
                                .foregroundStyle(theme.textDim)
                            Spacer()
                            Button("Reload") {
                                Task { await store.loadRunLog(id: session.id) }
                            }
                            .buttonStyle(.plain)
                            .font(mono(9, .medium))
                            .foregroundStyle(theme.accent)
                        }
                        Text(String(logResp.log.suffix(2400)))
                            .font(mono(9.5))
                            .foregroundStyle(theme.textMuted)
                            .lineLimit(12)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(6)
                            .background(theme.card)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                    }
                }
                if let diff = logResp.diff, !diff.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Worktree diff")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textDim)
                        Text(String(diff.prefix(2400)))
                            .font(mono(9))
                            .foregroundStyle(theme.textMuted)
                            .lineLimit(12)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(6)
                            .background(theme.card)
                            .clipShape(RoundedRectangle(cornerRadius: 5))
                    }
                }
            }

            if !session.steps.isEmpty {
                Button(action: { showPipeline.toggle() }) {
                    HStack(spacing: 5) {
                        Image(systemName: showPipeline ? "chevron.down" : "chevron.right")
                            .font(.system(size: 8.5, weight: .semibold))
                        Text("Pipeline (\(session.steps.count) steps)")
                            .font(mono(9.5, .medium))
                    }
                    .foregroundStyle(theme.textMuted)
                }
                .buttonStyle(.plain)
                .focusable(false)

                if showPipeline {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(Array(session.steps.prefix(8))) { step in
                            HStack(spacing: 6) {
                                Circle()
                                    .fill(step.tone == "error" ? theme.err : theme.accent)
                                    .frame(width: 4, height: 4)
                                Text(step.title)
                                    .font(mono(9.5, .medium))
                                    .foregroundStyle(theme.text)
                                Text(step.detail)
                                    .font(mono(9.5))
                                    .foregroundStyle(theme.textDim)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                            }
                        }
                    }
                }
            }
        }
    }

    private func tag(_ label: String, _ value: String) -> some View {
        HStack(spacing: 3) {
            Text(label)
                .foregroundStyle(theme.textDim)
            Text(value.isEmpty ? "—" : value)
                .foregroundStyle(theme.text)
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .font(mono(9.5))
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .background(theme.card)
        .clipShape(RoundedRectangle(cornerRadius: 5))
    }

    private func keyValue(_ label: String, _ value: String) -> some View {
        HStack(spacing: 4) {
            Text(label)
                .foregroundStyle(theme.textDim)
            Text(value)
                .foregroundStyle(theme.textMuted)
                .monospacedDigit()
        }
        .font(mono(9.5))
    }
}

// MARK: - Store extensions

extension RouterStore {
    var avgDuration: String {
        guard let d = snapshot?.overview.avg_duration_s else { return "--" }
        return String(format: "%.1fs", d)
    }
    var successPct: String {
        let total = max(completedCount + failedCount, 1)
        return "\(Int(Double(completedCount) / Double(total) * 100))%"
    }
    var watchdogSummary: String {
        guard let w = watchdog else { return "--" }
        return String(format: "%.0f%% · %.0fG", w.ram_used_pct, w.free_disk_gb)
    }
    var burstSummary: String {
        guard let w = watchdog else { return "0/45" }
        return "\(w.subscription_burst_used)/\(w.subscription_burst_cap)"
    }
}

// MARK: - Compact Idle / Active Menu Bar Body (Stats-style Switchable View)

struct CompactPopoverBody: View {
    @ObservedObject var store: RouterStore
    @ViewState private var showHostJobs: Bool = false
    @Environment(\.colorScheme) private var colorScheme

    private var theme: ThemePalette { ThemePalette(colorScheme: colorScheme) }
    private var isActive: Bool { !store.liveWorkers.isEmpty || !store.waitingCheckpoints.isEmpty }

    private var rpmStats: (used: Int, cap: Int) {
        let watchdogUsed = store.watchdog?.provider_rpm_used.values.reduce(0, +) ?? 0
        let used = watchdogUsed > 0 ? watchdogUsed : (store.rpmCheck?.rpm_used ?? 0)
        let cap = max(store.workers.reduce(0) { $0 + $1.rpm_limit }, store.rpmCheck?.rpm_limit ?? 1)
        return (used, max(cap, 1))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if isActive {
                compactActiveView
            } else {
                compactIdleView
            }
        }
        .padding(14)
    }

    private var compactIdleView: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Text("Router Status")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(theme.text)
                if store.completedCount + store.failedCount > 0 {
                    Text("\(store.completedCount) ok · \(store.failedCount) fail (\(store.successPct))")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                        .monospacedDigit()
                }
                Spacer()
                if let skills = store.snapshot?.indexed_skills_count {
                    Text("\(skills) indexed · Idle")
                        .font(mono(10.5))
                        .foregroundStyle(theme.textMuted)
                } else {
                    Text("Idle")
                        .font(mono(11))
                        .foregroundStyle(theme.textMuted)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(theme.border))

            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Managed Jobs")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(theme.text)
                    Spacer()
                    Text("\(store.managedJobs.count) tasks")
                        .font(mono(9.5))
                        .foregroundStyle(theme.textDim)
                }
                ForEach(Array(store.managedJobs.prefix(5))) { job in
                    let isPaused = job.paused == true || job.health == "paused"
                    let isRunning = job.running_pid != nil || job.health == "running"
                    HStack(spacing: 8) {
                        Image(systemName: isPaused ? "pause.circle" : "clock")
                            .font(.system(size: 11))
                            .foregroundStyle(theme.textMuted)
                        Text(job.name)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(theme.text)
                            .lineLimit(1)
                        Spacer()
                        Circle()
                            .fill(isRunning ? theme.ok : (isPaused ? theme.warn : theme.textDim))
                            .frame(width: 6, height: 6)
                        Text(isRunning ? "Active" : (isPaused ? "Paused" : "Ready"))
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(isRunning ? theme.ok : (isPaused ? theme.warn : theme.textMuted))
                        Button(action: { Task { await store.runCronNow(job.name) } }) {
                            Image(systemName: "play.fill")
                                .font(.system(size: 9))
                                .foregroundStyle(theme.textMuted)
                                .frame(width: 20, height: 20)
                        }
                        .buttonStyle(.plain)
                        .focusable(false)
                        Button(action: { Task { await store.toggleCron(job.name) } }) {
                            Image(systemName: "gearshape")
                                .font(.system(size: 10))
                                .foregroundStyle(theme.textMuted)
                                .frame(width: 20, height: 20)
                        }
                        .buttonStyle(.plain)
                        .focusable(false)
                    }
                    .padding(.vertical, 2)
                }
                if store.managedJobs.isEmpty {
                    Text("No managed cron tasks configured")
                        .font(mono(10))
                        .foregroundStyle(theme.textDim)
                }
            }

            if !store.discoveredJobs.isEmpty {
                Divider().background(theme.borderSoft)
                VStack(alignment: .leading, spacing: 6) {
                    Button(action: { showHostJobs.toggle() }) {
                        HStack {
                            Image(systemName: showHostJobs ? "chevron.down" : "chevron.right")
                                .font(.system(size: 9, weight: .semibold))
                            Text("Host LaunchAgents (\(store.discoveredJobs.count) read-only)")
                                .font(.system(size: 11, weight: .medium))
                            Spacer()
                            Text(showHostJobs ? "Hide" : "Show")
                                .font(mono(9.5))
                        }
                        .foregroundStyle(theme.textMuted)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .focusable(false)

                    if showHostJobs {
                        ForEach(Array(store.discoveredJobs.prefix(5))) { job in
                            let sched = (job.schedule ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                            let health = (job.health ?? "idle").trimmingCharacters(in: .whitespacesAndNewlines)
                            HStack(spacing: 8) {
                                Text(sched.isEmpty ? job.name : "\(sched) · \(job.name)")
                                    .font(mono(10.5))
                                    .foregroundStyle(theme.text)
                                    .lineLimit(1)
                                Spacer()
                                Circle()
                                    .fill(health == "running" ? theme.ok : theme.textDim)
                                    .frame(width: 6, height: 6)
                                Text(health.capitalized)
                                    .font(.system(size: 10.5))
                                    .foregroundStyle(health == "running" ? theme.ok : theme.textMuted)
                            }
                        }
                    }
                }
            }

            Divider().background(theme.borderSoft)

            VStack(alignment: .leading, spacing: 5) {
                HStack {
                    Text("Recent Sessions")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(theme.text)
                    Spacer()
                    Button("Dashboard") {
                        store.menuBarLayout = .classic
                    }
                    .buttonStyle(.plain)
                    .font(mono(9.5, .medium))
                    .foregroundStyle(theme.accent)
                    .focusable(false)
                }
                ForEach(Array(store.sessions.prefix(5))) { sess in
                    let timeStr = Date(timeIntervalSince1970: sess.ts).formatted(.dateTime.hour().minute().second())
                    let badge = sess.state == "done" ? "[OK]" : "[\(sess.state.uppercased())]"
                    let rowColor: Color = sess.state == "done" ? theme.ok : ((sess.state == "unverified" || sess.state == "running" || sess.state == "leased") ? theme.warn : (sess.state == "killed" ? theme.textDim : theme.err))
                    Button(action: {
                        store.expandedSession = sess.id
                        store.menuBarLayout = .classic
                        Task { await store.loadRunLog(id: sess.id) }
                    }) {
                        HStack(spacing: 6) {
                            Text("\(timeStr) -> \(String(format: "%.1fs", sess.duration_s)) \(badge)")
                                .font(mono(10))
                                .foregroundStyle(rowColor)
                                .monospacedDigit()
                            Spacer()
                            Text(sess.worker)
                                .font(mono(9.5))
                                .foregroundStyle(theme.textDim)
                                .lineLimit(1)
                            Image(systemName: "chevron.right")
                                .font(.system(size: 8.5))
                                .foregroundStyle(theme.textDim)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                }
            }
        }
    }

    private var compactActiveView: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let cpExec = store.waitingCheckpoints.first, let cp = cpExec.waiting_checkpoint {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Human Checkpoint: \(cp.label)")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(theme.warn)
                    Text(cp.message)
                        .font(mono(10))
                        .foregroundStyle(theme.text)
                    HStack(spacing: 8) {
                        Button("Approve & Resume") {
                            Task { await store.resumeGraph(graphId: cpExec.graph_id, executionId: cpExec.execution_id, action: "approve") }
                        }
                        .buttonStyle(.plain)
                        .font(mono(10, .semibold))
                        .foregroundStyle(theme.card)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .background(theme.ok)
                        .clipShape(RoundedRectangle(cornerRadius: 6))

                        Button("Reject") {
                            Task { await store.resumeGraph(graphId: cpExec.graph_id, executionId: cpExec.execution_id, action: "reject") }
                        }
                        .buttonStyle(.plain)
                        .font(mono(10, .medium))
                        .foregroundStyle(theme.err)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .background(theme.card2)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                    }
                }
                .padding(10)
                .background(theme.warn.opacity(0.10))
                .clipShape(RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(theme.warn.opacity(0.35)))
            }

            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) {
                    Text("Caller -> Router -> Workers")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(theme.text)
                    Spacer()
                    Text("\(store.liveWorkers.count) active")
                        .font(mono(10))
                        .foregroundStyle(theme.ok)
                }

                ForEach(Array(store.liveWorkers.prefix(4))) { w in
                    HStack(spacing: 8) {
                        Text(w.caller ?? "cli")
                            .font(mono(10, .medium))
                            .foregroundStyle(theme.textMuted)
                            .lineLimit(1)
                        Image(systemName: "arrow.right")
                            .font(.system(size: 9))
                            .foregroundStyle(theme.textDim)
                        Text(w.worker)
                            .font(mono(10.5, .semibold))
                            .foregroundStyle(theme.text)
                            .lineLimit(1)
                        Spacer()
                        Text(store.sandbox?.default_local_tier ?? "seatbelt")
                            .font(mono(9))
                            .foregroundStyle(theme.accent)
                        Button("Kill") {
                            Task { await store.killWorker(pid: w.pid) }
                        }
                        .buttonStyle(.plain)
                        .font(mono(9.5, .medium))
                        .foregroundStyle(theme.err)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(theme.err.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 4))
                    }
                    .padding(.vertical, 3)
                }
            }
            .padding(10)
            .background(theme.card)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(theme.border))

            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("RAM Disk Usage")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(theme.text)
                        Spacer()
                        Text(store.watchdogSummary)
                            .font(mono(9.5))
                            .foregroundStyle(theme.textMuted)
                            .monospacedDigit()
                    }
                    GeometryReader { geo in
                        let pct = min(max((store.watchdog?.ram_used_pct ?? 40) / 100.0, 0.05), 1.0)
                        ZStack(alignment: .leading) {
                            RoundedRectangle(cornerRadius: 3).fill(theme.card2)
                            RoundedRectangle(cornerRadius: 3).fill(theme.ok).frame(width: geo.size.width * pct)
                        }
                    }
                    .frame(height: 8)
                }

                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("RPM Headroom")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(theme.text)
                        Spacer()
                        Text("\(rpmStats.used)/\(rpmStats.cap)")
                            .font(mono(9.5))
                            .foregroundStyle(theme.textMuted)
                            .monospacedDigit()
                    }
                    GeometryReader { geo in
                        let pct = min(max(Double(rpmStats.used) / Double(rpmStats.cap), 0.05), 1.0)
                        ZStack(alignment: .leading) {
                            RoundedRectangle(cornerRadius: 3).fill(theme.card2)
                            RoundedRectangle(cornerRadius: 3).fill(theme.accent).frame(width: geo.size.width * pct)
                        }
                    }
                    .frame(height: 8)
                }
            }

            HStack(spacing: 8) {
                Button("Dashboard") {
                    store.menuBarLayout = .classic
                }
                .buttonStyle(.plain)
                .font(mono(10, .medium))
                .foregroundStyle(theme.accent)
                .padding(.horizontal, 12)
                .padding(.vertical, 5)
                .background(theme.accentWash)
                .clipShape(RoundedRectangle(cornerRadius: 6))

                Button("Setup") {
                    store.setupTab = .selfConfig
                    store.showSetup = true
                }
                .buttonStyle(.plain)
                .font(mono(10, .medium))
                .foregroundStyle(theme.text)
                .padding(.horizontal, 12)
                .padding(.vertical, 5)
                .background(theme.card2)
                .clipShape(RoundedRectangle(cornerRadius: 6))

                Button("Keys") {
                    store.setupTab = .keys
                    store.showSetup = true
                }
                .buttonStyle(.plain)
                .font(mono(10, .medium))
                .foregroundStyle(theme.text)
                .padding(.horizontal, 12)
                .padding(.vertical, 5)
                .background(theme.card2)
                .clipShape(RoundedRectangle(cornerRadius: 6))

                Spacer()
            }

            VStack(alignment: .leading, spacing: 5) {
                Text("Live Sessions")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(theme.text)
                ForEach(Array(store.sessions.prefix(4))) { sess in
                    let statusLabel = sess.state == "done" ? "Verified" : sess.state.capitalized
                    let statusColor: Color = sess.state == "done" ? theme.ok : ((sess.state == "unverified" || sess.state == "running" || sess.state == "leased") ? theme.warn : (sess.state == "killed" ? theme.textMuted : theme.err))
                    Button(action: {
                        store.expandedSession = sess.id
                        store.menuBarLayout = .classic
                        Task { await store.loadRunLog(id: sess.id) }
                    }) {
                        HStack(spacing: 8) {
                            Text(sess.prompt)
                                .font(mono(10))
                                .foregroundStyle(theme.text)
                                .lineLimit(1)
                            Spacer()
                            Text(statusLabel)
                                .font(mono(9.5, .semibold))
                                .foregroundStyle(statusColor)
                            Image(systemName: "chevron.right")
                                .font(.system(size: 8.5))
                                .foregroundStyle(theme.textDim)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .focusable(false)
                }
            }
        }
    }
}

