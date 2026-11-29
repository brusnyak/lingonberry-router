import XCTest
@testable import LingonberryBar

final class ModelDecodingTests: XCTestCase {
    func testDecodesSnapshotWithIdealStateFields() throws {
        let json = """
        {
          "ts": 1732896000.0,
          "overview": {
            "running": 1,
            "live_workers": 1,
            "completed_24h": 4,
            "failed_24h": 0,
            "avg_duration_s": 2.1,
            "cost_24h_usd": 0.0,
            "calls_24h": 4,
            "cpu_pct": 18.5
          },
          "workers": [
            {
              "name": "pi:nim:NIM_1",
              "status": "idle",
              "calls_24h": 4,
              "ok_24h": 4,
              "key": "NIM_1",
              "provider": "nim",
              "cooling_remaining_s": 0,
              "rpm_limit": 40,
              "inflight": 0,
              "cost_tier": "free_tier"
            }
          ],
          "workers_live": [],
          "sessions": [],
          "jobs": [],
          "cron_live": [],
          "router": { "up": true, "serve": true, "proxy": true },
          "system": { "cpu_pct": 18.5, "ram_used_gb": 12.0, "ram_total_gb": 32.0 },
          "telemetry": [],
          "readiness": {
            "daemon_ok": true,
            "dispatch_ready": true,
            "pi_installed": true,
            "pi_path": "/opt/homebrew/bin/pi",
            "mini_harness_ready": true,
            "agents_count": 3,
            "free_keys_count": 5,
            "paid_keys_count": 0,
            "external_skills_count": 4,
            "indexed_cold_skills_count": 27,
            "prompt_templates_count": 8,
            "trusted_workspaces_count": 1,
            "mcp_configured_agents": ["claude", "codex"],
            "mode": "free_first",
            "recommendations": []
          },
          "trusted_workspaces": [
            {
              "path": "/Users/dev/project",
              "project_hash": "a1b2c3d4e5f6",
              "config_sha256": "deadbeef",
              "profiles": ["staging"],
              "trusted_at": "2026-11-29T16:00:00Z"
            }
          ],
          "indexed_skills_count": 27,
          "prompt_templates_count": 8
        }
        """.data(using: .utf8)!

        let snap = try JSONDecoder().decode(Snapshot.self, from: json)
        XCTAssertEqual(snap.readiness?.daemon_ok, true)
        XCTAssertEqual(snap.readiness?.dispatch_ready, true)
        XCTAssertEqual(snap.readiness?.indexed_cold_skills_count, 27)
        XCTAssertEqual(snap.readiness?.mcp_configured_agents, ["claude", "codex"])
        XCTAssertEqual(snap.trusted_workspaces?.first?.profiles, ["staging"])
        XCTAssertEqual(snap.indexed_skills_count, 27)
        XCTAssertEqual(snap.prompt_templates_count, 8)
    }

    func testDecodesDoctorAndLibraryPayloads() throws {
        let doctorJson = """
        {
          "ok": true,
          "daemon_ok": true,
          "dispatch_ready": false,
          "token_ok": true,
          "needs_keys": true,
          "port": 8799,
          "agents": 1,
          "keys": 0,
          "workers": 0,
          "readiness": {
            "daemon_ok": true,
            "dispatch_ready": false,
            "pi_installed": false,
            "mini_harness_ready": true,
            "agents_count": 1,
            "free_keys_count": 0,
            "paid_keys_count": 0,
            "external_skills_count": 0,
            "mode": "needs_setup",
            "recommendations": ["Add free NIM key"]
          },
          "workspace_trust": {
            "trusted": false,
            "reason": "Workspace has unverified fnox.toml",
            "project_hash": "1234567890ab",
            "profiles": []
          }
        }
        """.data(using: .utf8)!

        let doc = try JSONDecoder().decode(DoctorResponse.self, from: doctorJson)
        XCTAssertTrue(doc.daemon_ok)
        XCTAssertFalse(doc.dispatch_ready)
        XCTAssertEqual(doc.workspace_trust?.trusted, false)

        let hygieneJson = """
        {
          "pruned_runs": 12,
          "pruned_receipts": 12,
          "pruned_worktrees": 2,
          "deduped_memory_lines": 5,
          "vacuumed": true,
          "ran_at": "2026-11-29T16:10:00Z"
        }
        """.data(using: .utf8)!

        let report = try JSONDecoder().decode(HygieneReport.self, from: hygieneJson)
        XCTAssertEqual(report.pruned_runs, 12)
        XCTAssertTrue(report.vacuumed)
    }
}
