#!/usr/bin/env python3
"""Exercise the installer transaction with fake bundles/commands, never real apps."""
from contextlib import closing
import os
from pathlib import Path
import subprocess
import tempfile
import sqlite3
import sys
import unittest

INSTALLER = Path(__file__).with_name("install_app.sh")


class InstallerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.home = self.root / "home"
        self.bin = self.home / ".cargo/bin"
        self.bin.mkdir(parents=True)
        self.apps = self.root / "Applications"
        self.apps.mkdir()
        self.dest = self.apps / "Lingonberry Router.app"
        self.source = self.root / "download/Lingonberry Router.app"
        self.bundle(self.source, "new")
        self.bundle(self.dest, "old")
        self.command(self.bin / "lingonberry-core", "echo 'lingonberry-core old'")
        state = self.home / ".lingonberry"
        state.mkdir()
        (state / "config.json").write_text('{"preserve":true}')
        (state / "api.token").write_text("test-token")
        self.db = sqlite3.connect(state / "router.db")
        self.addCleanup(self.db.close)
        self.db.execute("pragma journal_mode=WAL")
        self.db.execute("create table retained (value text)")
        self.db.execute("insert into retained values ('history')")
        self.db.commit()
        self.mocks = self.root / "commands"
        self.mocks.mkdir()
        for name, body in {
            "uname": "echo Darwin",
            "codesign": '[ "${FAIL_SIGNATURE:-0}" != 1 ]',
            "ditto": 'cp -R "$1" "$2"',
            "lsof": 'exit 1',
            "pgrep": 'exit 1',
            "open": '[ "${FAIL_OPEN:-0}" != 1 ] || exit 1\ntouch "$HOME/started"',
            "curl": '''
if [[ "$*" != *"/api/mcp"* ]]; then exit 0; fi
read -r header
[[ "$header" == "Authorization: Bearer test-token" && "${FAIL_MCP:-0}" != 1 ]] || exit 22
printf '%s\n' '{"result":{"tools":[{"name":"lb_brief"},{"name":"lb_skill"},{"name":"lb_run"},{"name":"lb_fanout"},{"name":"lb_status"}]}}'
''',
            "ln": '[ "${FAIL_LINK:-0}" != 1 ] || exit 1\nexec /bin/ln "$@"',
        }.items():
            self.command(self.mocks / name, body)
        sqlite = self.mocks / "sqlite3"
        sqlite.write_text(f"#!{sys.executable}\nimport sqlite3,sys\nc=sqlite3.connect(sys.argv[1]);c.execute(sys.argv[2]);c.close()\n")
        sqlite.chmod(0o755)

    @staticmethod
    def command(path, body):
        path.write_text("#!/bin/bash\n" + body + "\n")
        path.chmod(0o755)

    def bundle(self, path, version):
        directory = path / "Contents/MacOS"
        directory.mkdir(parents=True)
        self.command(directory / "lingonberry-core", f"echo 'lingonberry-core {version}'")
        self.command(directory / "lingonberry-tray", "exit 0")

    def install(self, launch=False, **overrides):
        env = dict(os.environ, HOME=str(self.home), PATH=f"{self.mocks}:/usr/bin:/bin")
        env.pop("LINGONBERRY_HOME", None)
        env.update(overrides)
        args = [
            "/bin/bash", str(INSTALLER), "--app", str(self.source),
            "--applications-dir", str(self.apps), "--backup-dir", str(self.root / "backups"),
            "--bin-dir", str(self.bin),
        ]
        if not launch:
            args.append("--no-launch")
        return subprocess.run(args, env=env, text=True, capture_output=True)

    def core_version(self):
        return subprocess.check_output([self.dest / "Contents/MacOS/lingonberry-core"], text=True).strip()

    def test_upgrade_preserves_data_and_replaces_legacy_core(self):
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.core_version(), "lingonberry-core new")
        for name in ["lingonberry", "lingonberry-core"]:
            self.assertEqual((self.bin / name).resolve(), (self.dest / "Contents/MacOS/lingonberry-core").resolve())
        self.assertEqual((self.home / ".lingonberry/api.token").read_text(), "test-token")
        self.assertEqual((self.home / ".lingonberry/config.json").read_text(), '{"preserve":true}')
        self.assertTrue(list((self.root / "backups").glob("*/previous.app")))
        snapshot = next((self.root / "backups").glob("*/router.db"))
        with sqlite3.connect(snapshot) as db:
            self.assertEqual(db.execute("select value from retained").fetchone()[0], "history")
        self.assertEqual(snapshot.stat().st_mode & 0o777, 0o600)
        # A second upgrade replaces the same bundle; existing links still follow it.
        self.assertEqual(self.install().returncode, 0)
        self.assertEqual(self.core_version(), "lingonberry-core new")

    def test_fresh_install_without_registered_app(self):
        self.dest.rename(self.root / "removed-old.app")
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.core_version(), "lingonberry-core new")

    def test_invalid_signature_leaves_install_untouched(self):
        self.command(self.source / "Contents/MacOS/lingonberry-core", 'touch "$HOME/source-ran"\necho "lingonberry-core new"')
        self.assertNotEqual(self.install(FAIL_SIGNATURE="1").returncode, 0)
        self.assertFalse((self.home / "source-ran").exists())
        self.assertEqual(self.core_version(), "lingonberry-core old")
        self.assertFalse((self.bin / "lingonberry-core").is_symlink())

    def test_link_failure_rolls_back_app_and_old_executable(self):
        result = self.install(FAIL_LINK="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.core_version(), "lingonberry-core old")
        self.assertFalse((self.bin / "lingonberry-core").is_symlink())
        self.assertFalse((self.bin / "lingonberry").exists())

    def test_unrelated_executable_is_not_replaced(self):
        self.command(self.bin / "lingonberry-core", "echo unrelated")
        result = self.install()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("unrecognized legacy command", result.stderr)
        self.assertEqual(self.core_version(), "lingonberry-core old")

    def test_daemon_left_as_zombie_counts_as_stopped(self):
        # An MCP bridge that spawned the daemon may not reap it; kill -0 still succeeds.
        daemon = subprocess.Popen(["/bin/sleep", "60"])
        self.addCleanup(daemon.wait)
        self.addCleanup(daemon.kill)
        core = self.dest / "Contents/MacOS/lingonberry-core"
        self.command(self.mocks / "lsof", f'if [[ "$*" == *"-d txt"* ]]; then echo "n{core}"; else echo {daemon.pid}; fi')
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_foreign_port_owner_is_not_stopped(self):
        self.command(self.mocks / "lsof", 'if [[ "$*" == *"-d txt"* ]]; then echo n/other/server; else echo 12345; fi')
        result = self.install(launch=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("another executable", result.stderr)
        self.assertEqual(self.core_version(), "lingonberry-core old")

    def test_isolated_offline_upgrade_leaves_default_listener_and_uses_custom_state(self):
        daemon = subprocess.Popen(["/bin/sleep", "60"])
        self.addCleanup(daemon.wait)
        self.addCleanup(daemon.kill)
        default_core = self.home / ".local/bin/lingonberry-core"
        self.command(self.mocks / "lsof", f'if [[ "$*" == *"-d txt"* ]]; then echo "n{default_core}"; else echo {daemon.pid}; fi')
        custom_state = self.root / "isolated-state"
        custom_state.mkdir()
        (custom_state / "config.json").write_text('{"isolated":true}')
        with closing(sqlite3.connect(custom_state / "router.db")) as db:
            self.db.backup(db)
        result = self.install(LINGONBERRY_HOME=str(custom_state))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIsNone(daemon.poll())
        self.assertEqual(self.core_version(), "lingonberry-core new")
        backup = next((self.root / "backups").iterdir())
        self.assertEqual((backup / "config.json").read_text(), '{"isolated":true}')
        self.assertFalse((backup / "api.token").exists())
        with sqlite3.connect(backup / "router.db") as db:
            self.assertEqual(db.execute("select value from retained").fetchone()[0], "history")

    def test_launch_failure_restores_old_install(self):
        result = self.install(launch=True, FAIL_OPEN="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.core_version(), "lingonberry-core old")
        self.assertFalse((self.bin / "lingonberry-core").is_symlink())

    def test_successful_launch_requires_bundled_daemon(self):
        body = '[[ -f "$HOME/started" ]] || exit 1\nif [[ "$*" == *"-d txt"* ]]; then echo "n$TEST_CORE"; else echo 99999999; fi'
        self.command(self.mocks / "lsof", body)
        result = self.install(launch=True, TEST_CORE=str(self.dest / "Contents/MacOS/lingonberry-core"))
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_healthy_daemon_with_broken_mcp_restores_old_install(self):
        body = '[[ -f "$HOME/started" ]] || exit 1\nif [[ "$*" == *"-d txt"* ]]; then echo "n$TEST_CORE"; else echo 99999999; fi'
        self.command(self.mocks / "lsof", body)
        result = self.install(launch=True, FAIL_MCP="1", TEST_CORE=str(self.dest / "Contents/MacOS/lingonberry-core"))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("authenticated MCP check", result.stderr)
        self.assertEqual(self.core_version(), "lingonberry-core old")
        self.assertFalse((self.bin / "lingonberry-core").is_symlink())
        self.assertEqual(self.db.execute("select value from retained").fetchone()[0], "history")

    def test_healthy_foreign_daemon_triggers_rollback(self):
        body = '[[ -f "$HOME/started" ]] || exit 1\nif [[ "$*" == *"-d txt"* ]]; then echo n/other/server; else echo 99999999; fi'
        self.command(self.mocks / "lsof", body)
        result = self.install(launch=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("healthy listener uses another core", result.stderr)
        self.assertEqual(self.core_version(), "lingonberry-core old")


if __name__ == "__main__":
    unittest.main()
