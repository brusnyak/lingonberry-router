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

    func testDecodesStatusHeartbeatHermesChopEvalAndCriticalPath() throws {
        let heartbeatJson = """
        {
          "ts": 1732896005.0,
          "running": 2,
          "live_workers": 2,
          "completed_24h": 14,
          "failed_24h": 1,
          "waiting_checkpoints": 1,
          "pending_tickets": 0,
          "pending_proposals": 1,
          "rpm_used_total": 18,
          "ram_used_pct": 52.4,
          "rss_mb": 21.8
        }
        """.data(using: .utf8)!
        let hb = try JSONDecoder().decode(StatusHeartbeat.self, from: heartbeatJson)
        XCTAssertEqual(hb.running, 2)
        XCTAssertEqual(hb.pending_proposals, 1)
        XCTAssertLessThan(hb.rss_mb, 30.0)

        let hermesJson = """
        {
          "enabled": true,
          "auto_apply_passed": false,
          "fts_indexed_runs": 42,
          "priors_count": 6,
          "pending_proposals": 1,
          "applied_proposals": 2,
          "stalled_runs_detected": 1,
          "priors": [
            {
              "key": "debug_fix::execute::pi:nim",
              "cognitive_mode": "debug_fix",
              "task_class": "debug_fix",
              "worker": "pi:nim",
              "model": "nvidia/nemotron-3.5-lightning-30b-a3b",
              "attempts": 5,
              "successes": 4,
              "stalls": 0,
              "avg_elapsed_ms": 1820.0,
              "updated_at": 1732896000.0
            }
          ],
          "proposals": [
            {
              "id": "prop-1234",
              "created_at": "2026-11-29T16:15:00Z",
              "status": "pending",
              "target_path": "steering/prop-1234.md",
              "title": "Guardrail for recurring timeout",
              "rationale": "Observed 2x repeated error",
              "diff_text": "+ Enter gather diagnostics first",
              "trigger_signature": "stall_timeout"
            }
          ]
        }
        """.data(using: .utf8)!
        let hermes = try JSONDecoder().decode(HermesLearningSummary.self, from: hermesJson)
        XCTAssertEqual(hermes.fts_indexed_runs, 42)
        XCTAssertEqual(hermes.proposals.first?.id, "prop-1234")

        let chopJson = """
        {
          "evaluated_at": "2026-11-29T16:20:00Z",
          "live_api_used": false,
          "recommended_default": "structural",
          "strategies": [
            {
              "strategy": "structural",
              "prompts_evaluated": 20,
              "gate_pass_rate": 0.95,
              "avg_makespan_ms": 1450.0,
              "total_tokens": 0,
              "rpm_calls": 0,
              "path_lease_overlap_rate": 0.0,
              "valid_dag_rate": 1.0,
              "auto_promoted_count": 14
            }
          ],
          "cases": []
        }
        """.data(using: .utf8)!
        let chop = try JSONDecoder().decode(ChopEvalReport.self, from: chopJson)
        XCTAssertEqual(chop.recommended_default, "structural")
        XCTAssertEqual(chop.strategies.first?.path_lease_overlap_rate, 0.0)

        let cpJson = """
        {
          "graph_id": "preset-fanout-review",
          "total_est_ms": 4800,
          "wave_count": 3,
          "critical_node_ids": ["plan", "build_backend", "verify"],
          "waves": [["plan"], ["build_backend", "build_ui"], ["verify"]],
          "nodes": [
            {
              "node_id": "plan",
              "label": "Plan",
              "est_ms": 1200,
              "earliest_start_ms": 0,
              "earliest_finish_ms": 1200,
              "latest_start_ms": 0,
              "slack_ms": 0,
              "on_critical_path": true
            }
          ]
        }
        """.data(using: .utf8)!
        let cp = try JSONDecoder().decode(CriticalPathSummary.self, from: cpJson)
        XCTAssertEqual(cp.wave_count, 3)
        XCTAssertEqual(cp.critical_node_ids.count, 3)
    }

    func testDecodesBriefResponseAndAssetEntry() throws {
        let briefJson = """
        {
          "task": "debug failing rust test",
          "abstained": false,
          "reranked": true,
          "hits": [
            {
              "id": "skill-123",
              "kind": "skill",
              "name": "systematic-debugging",
              "one_line": "Trace root cause before changing code.",
              "path": "/Users/dev/.agent-skills/systematic-debugging/SKILL.md",
              "why": "name:systematic, fts:bm25, rerank:nim-1b",
              "score": 4.82
            }
          ],
          "past_failures": [
            {
              "run_id": "run-abc",
              "worker": "pi:nim",
              "error": "cargo test timed out"
            }
          ]
        }
        """.data(using: .utf8)!
        let brief = try JSONDecoder().decode(BriefResponse.self, from: briefJson)
        XCTAssertFalse(brief.abstained)
        XCTAssertTrue(brief.reranked)
        XCTAssertEqual(brief.hits.first?.kind, "skill")
        XCTAssertEqual(brief.past_failures.first?.run_id, "run-abc")

        let entryJson = """
        {
          "id": "cmd-verify",
          "name": "verify",
          "description": "Run test and build gates",
          "vault_path": "/Users/dev/.claude/commands",
          "skill_path": "/Users/dev/.claude/commands/verify.md",
          "source_kind": "global_skill",
          "kind": "command",
          "tags": ["gate", "test"],
          "aliases": ["check"],
          "invocation": "/verify",
          "gate": "test",
          "est_tokens": 120,
          "sha256": "deadbeef",
          "score": 3.5
        }
        """.data(using: .utf8)!
        let entry = try JSONDecoder().decode(SkillIndexEntry.self, from: entryJson)
        XCTAssertEqual(entry.kind, "command")
        XCTAssertEqual(entry.aliases, ["check"])
        XCTAssertEqual(entry.invocation, "/verify")
        XCTAssertEqual(entry.gate, "test")
    }

    func testDecodesCheckReportAndArchiveResults() throws {
        let checkJson = """
        {
          "scanned_path": "/Users/dev/project",
          "generated_at": "2026-12-02T10:00:00Z",
          "summary": {
            "always_loaded_bytes": 6200,
            "always_loaded_tokens": 1550,
            "active_skills_count": 8,
            "cold_archive_count": 1,
            "stale_count": 2,
            "oversized_count": 1,
            "duplicate_count": 1,
            "reclaimable_bytes": 4800,
            "reclaimable_tokens": 1200
          },
          "always_loaded_files": [
            {
              "name": "AGENTS.md",
              "path": "/Users/dev/project/AGENTS.md",
              "bytes": 6200,
              "est_tokens": 1550,
              "scope": "workspace",
              "bloated": true
            }
          ],
          "findings": [
            {
              "kind": "stale_unused",
              "severity": "warn",
              "name": "legacy-helper",
              "path": "/Users/dev/project/.claude/skills/legacy-helper/SKILL.md",
              "bytes": 2400,
              "est_tokens": 600,
              "days_unused": 45,
              "reason": "0 reads recorded; 45 days old",
              "suggested_action": "lingonberry check --apply --archive legacy-helper"
            }
          ],
          "skill_stats": [],
          "archived": [
            {
              "id": "arch-1",
              "name": "old-deploy",
              "original_path": "/Users/dev/.claude/skills/old-deploy",
              "archive_path": "/Users/dev/.lingonberry/archive/skills/old-deploy-a1b2c3d4",
              "archived_at": "2026-12-01T12:00:00Z",
              "sha256": "deadbeef",
              "est_tokens": 500,
              "bytes": 2000
            }
          ],
          "suggested_commands": ["lingonberry check --apply --archive legacy-helper"],
          "brief": null
        }
        """.data(using: .utf8)!
        let report = try JSONDecoder().decode(CheckReport.self, from: checkJson)
        XCTAssertEqual(report.summary.stale_count, 2)
        XCTAssertEqual(report.always_loaded_files.first?.bloated, true)
        XCTAssertEqual(report.findings.first?.name, "legacy-helper")
        XCTAssertEqual(report.archived.first?.name, "old-deploy")

        let archiveJson = """
        {
          "ok": true,
          "archived": [
            {
              "id": "arch-2",
              "name": "legacy-helper",
              "original_path": "/Users/dev/project/.claude/skills/legacy-helper",
              "archive_path": "/Users/dev/.lingonberry/archive/skills/legacy-helper-12345678",
              "archived_at": "2026-12-02T10:01:00Z",
              "sha256": "cafebabe",
              "est_tokens": 600,
              "bytes": 2400
            }
          ],
          "skipped": [],
          "report": \(String(data: checkJson, encoding: .utf8)!)
        }
        """.data(using: .utf8)!
        let archived = try JSONDecoder().decode(ArchiveApplyResult.self, from: archiveJson)
        XCTAssertTrue(archived.ok)
        XCTAssertEqual(archived.archived.first?.name, "legacy-helper")

        let restoreJson = """
        {
          "ok": true,
          "restored": {
            "id": "arch-1",
            "name": "old-deploy",
            "original_path": "/Users/dev/.claude/skills/old-deploy",
            "archive_path": "/Users/dev/.lingonberry/archive/skills/old-deploy-a1b2c3d4",
            "archived_at": "2026-12-01T12:00:00Z",
            "sha256": "deadbeef",
            "est_tokens": 500,
            "bytes": 2000
          },
          "report": \(String(data: checkJson, encoding: .utf8)!)
        }
        """.data(using: .utf8)!
        let restored = try JSONDecoder().decode(RestoreSkillResult.self, from: restoreJson)
        XCTAssertTrue(restored.ok)
        XCTAssertEqual(restored.restored.name, "old-deploy")
    }

    func testDecodesObservabilityRunStatesWorkerHealthAndRunLog() throws {
        let snapJson = """
        {
          "ts": 1732896000.0,
          "overview": {
            "running": 0,
            "live_workers": 0,
            "completed_24h": 2,
            "failed_24h": 1
          },
          "workers": [
            {
              "name": "pi:nim:NIM_1",
              "status": "idle",
              "calls_24h": 5,
              "ok_24h": 4,
              "provider": "nim",
              "cooling_remaining_s": 0,
              "rpm_limit": 40,
              "inflight": 0,
              "success_rate_24h": 0.8,
              "top_error_24h": "stall_timeout",
              "configured_model": "nvidia/nemotron-3-ultra-550b-a55b",
              "healthy": true
            }
          ],
          "workers_live": [],
          "sessions": [
            {
              "id": "run-unv-1",
              "ts": 1732896000.0,
              "prompt": "inspect auth flow",
              "worker": "pi:nim",
              "state": "unverified",
              "duration_s": 1.4,
              "steps": [],
              "failure_class": "ungated",
              "log_path": "/Users/dev/.lingonberry/logs/run-unv-1.log",
              "worktree_path": "/tmp/lb-wt-1",
              "worktree_status": "ready_to_apply"
            },
            {
              "id": "run-kill-1",
              "ts": 1732896001.0,
              "prompt": "long run",
              "worker": "pi:groq",
              "state": "killed",
              "duration_s": 4.0,
              "steps": [],
              "failure_class": "killed_by_user"
            }
          ],
          "jobs": [],
          "cron_live": [],
          "router": { "up": true, "serve": true, "proxy": true },
          "system": {},
          "telemetry": []
        }
        """.data(using: .utf8)!
        let snap = try JSONDecoder().decode(Snapshot.self, from: snapJson)
        XCTAssertEqual(snap.workers.first?.success_rate_24h, 0.8)
        XCTAssertEqual(snap.workers.first?.configured_model, "nvidia/nemotron-3-ultra-550b-a55b")
        XCTAssertEqual(snap.workers.first?.healthy, true)
        XCTAssertEqual(snap.sessions.first?.state, "unverified")
        XCTAssertEqual(snap.sessions.first?.failure_class, "ungated")
        XCTAssertEqual(snap.sessions.first?.worktree_status, "ready_to_apply")
        XCTAssertEqual(snap.sessions.last?.state, "killed")
        XCTAssertEqual(snap.sessions.last?.failure_class, "killed_by_user")

        let logJson = """
        {
          "ok": true,
          "id": "run-unv-1",
          "state": "unverified",
          "failure_class": "ungated",
          "log_path": "/Users/dev/.lingonberry/logs/run-unv-1.log",
          "log": "stdout line 1\\nstderr line 2",
          "worktree_path": "/tmp/lb-wt-1",
          "worktree_status": "ready_to_apply",
          "changed_files": ["M core/src/server.rs"],
          "diff": "+let x = 1;"
        }
        """.data(using: .utf8)!
        let logResp = try JSONDecoder().decode(RunLogResponse.self, from: logJson)
        XCTAssertEqual(logResp.changed_files, ["M core/src/server.rs"])
        XCTAssertEqual(logResp.worktree_status, "ready_to_apply")
        XCTAssertEqual(logResp.diff, "+let x = 1;")

        let doctorHealthJson = """
        {
          "ok": false,
          "daemon_ok": true,
          "dispatch_ready": true,
          "all_workers_can_answer": false,
          "token_ok": true,
          "needs_keys": false,
          "port": 8799,
          "agents": 1,
          "keys": 1,
          "workers": 1,
          "worker_health": [
            {
              "id": "pi:google",
              "agent": "pi",
              "provider": "google",
              "configured_model": "gemini-2.5-flash",
              "can_answer": false,
              "healthy": false,
              "total_24h": 4,
              "ok_24h": 3,
              "fail_24h": 1,
              "success_rate_24h": 0.75,
              "top_error_24h": "auth_failed"
            }
          ],
          "readiness": {
            "daemon_ok": true,
            "dispatch_ready": true,
            "pi_installed": true,
            "mini_harness_ready": true,
            "agents_count": 1,
            "free_keys_count": 1,
            "paid_keys_count": 0,
            "external_skills_count": 0,
            "mode": "free_first",
            "recommendations": []
          }
        }
        """.data(using: .utf8)!
        let doc = try JSONDecoder().decode(DoctorResponse.self, from: doctorHealthJson)
        XCTAssertFalse(doc.ok)
        XCTAssertEqual(doc.all_workers_can_answer, false)
        XCTAssertEqual(doc.worker_health?.first?.success_rate_24h, 0.75)
        XCTAssertEqual(doc.worker_health?.first?.top_error_24h, "auth_failed")
    }

    func testDecodesSelectionSummary() throws {
        let json = """
        {
          "ts": 1732896000.0,
          "overview": { "running": 0, "live_workers": 0, "completed_24h": 0, "failed_24h": 0 },
          "workers": [],
          "workers_live": [],
          "sessions": [],
          "jobs": [],
          "cron_live": [],
          "router": { "up": true, "serve": true, "proxy": true },
          "system": {},
          "telemetry": [],
          "selection_summary": {
            "skills": 12,
            "commands": 5,
            "hooks": 2,
            "loops": 1,
            "agents": 3,
            "prompts": 8,
            "suggested_total": 40,
            "read_total": 12,
            "recent_events": [
              { "ts": 1732896000.0, "event_kind": "suggested", "skill_name": "systematic-debugging", "skill_id": "skill-123", "query_preview": "fix flaky test" },
              { "ts": 1732896010.0, "event_kind": "read", "skill_name": null, "skill_id": null, "query_preview": null }
            ]
          }
        }
        """.data(using: .utf8)!
        let snap = try JSONDecoder().decode(Snapshot.self, from: json)
        let summary = try XCTUnwrap(snap.selection_summary)
        XCTAssertEqual(summary.skills, 12)
        XCTAssertEqual(summary.commands, 5)
        XCTAssertEqual(summary.hooks, 2)
        XCTAssertEqual(summary.loops, 1)
        XCTAssertEqual(summary.agents, 3)
        XCTAssertEqual(summary.prompts, 8)
        XCTAssertEqual(summary.suggested_total, 40)
        XCTAssertEqual(summary.read_total, 12)
        XCTAssertEqual(summary.recent_events.count, 2)
        XCTAssertEqual(summary.recent_events.first?.event_kind, "suggested")
        XCTAssertEqual(summary.recent_events.first?.skill_name, "systematic-debugging")
        XCTAssertEqual(summary.recent_events.first?.skill_id, "skill-123")
        XCTAssertEqual(summary.recent_events.first?.query_preview, "fix flaky test")
        XCTAssertEqual(summary.recent_events.last?.skill_name, nil)
        XCTAssertEqual(summary.recent_events.last?.query_preview, nil)

        // Absent selection_summary decodes as nil.
        let bareJson = """
        {
          "ts": 1732896000.0,
          "overview": { "running": 0, "live_workers": 0, "completed_24h": 0, "failed_24h": 0 },
          "workers": [],
          "workers_live": [],
          "sessions": [],
          "jobs": [],
          "cron_live": [],
          "router": { "up": true, "serve": true, "proxy": true },
          "system": {},
          "telemetry": []
        }
        """.data(using: .utf8)!
        let bare = try JSONDecoder().decode(Snapshot.self, from: bareJson)
        XCTAssertNil(bare.selection_summary)

        // Missing recent_events defaults to empty, matching Rust #[serde(default)].
        let partialJson = """
        {
          "ts": 1732896000.0,
          "overview": { "running": 0, "live_workers": 0, "completed_24h": 0, "failed_24h": 0 },
          "workers": [],
          "workers_live": [],
          "sessions": [],
          "jobs": [],
          "cron_live": [],
          "router": { "up": true, "serve": true, "proxy": true },
          "system": {},
          "telemetry": [],
          "selection_summary": {
            "skills": 1,
            "commands": 0,
            "hooks": 0,
            "loops": 0,
            "agents": 0,
            "prompts": 0,
            "suggested_total": 0,
            "read_total": 0
          }
        }
        """.data(using: .utf8)!
        let partial = try JSONDecoder().decode(Snapshot.self, from: partialJson)
        XCTAssertEqual(partial.selection_summary?.recent_events.count, 0)
    }
}
