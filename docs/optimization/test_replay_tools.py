"""Small fixtures for benchmark receipts; never launch a release binary."""

import io
import json
from contextlib import contextmanager, redirect_stdout
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

import graph_structure
import replay
import workflow_replay
import windows_cancel
import windows_save


class ReplayToolsTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)

    def test_reference_rows_accept_shell_encodings_and_keep_record_order(self):
        baseline = [{"stage": "cold", "value": "före"}, {"stage": "undo", "value": "efter"}]
        text = "\n\n".join(json.dumps(row, ensure_ascii=False) for row in baseline)
        for encoding in ("utf-8", "utf-8-sig", "utf-16"):
            with self.subTest(encoding=encoding):
                reference = self.directory / "reference.jsonl"
                reference.write_bytes(text.encode(encoding))
                self.assertEqual(list(replay.reference_rows(reference)), baseline)

    def test_topology_ignores_uid_rewrites_but_detects_a_changed_output_slot(self):
        def topology(source, target, outlets, chosen, port):
            a, b = outlets
            path = self.directory / "package.sbs"
            path.write_text(
                f'<package><graph><compNode><uid v="{source}"/><compOutputs>'
                f'<compOutput><uid v="{a}"/></compOutput><compOutput><uid v="{b}"/></compOutput>'
                f'</compOutputs></compNode><compNode><uid v="{target}"/><connections>'
                f'<connection><identifier v="{port}"/><connRef v="{source}"/>'
                f'<connRefOutput v="{chosen}"/></connection></connections></compNode></graph></package>',
                encoding="utf-8",
            )
            return graph_structure.inspect_xml(path)

        initial = topology(52, 61, (115, 116), 115, "input:0")
        remapped = topology(8, 7, (6, 5), 6, "input")
        rewired = topology(8, 7, (6, 5), 5, "input")
        self.assertEqual(initial, remapped)
        self.assertEqual(remapped["connection"], rewired["connection"])
        self.assertNotEqual(remapped["wire_sha256"], rewired["wire_sha256"])

    def test_mcp_ignores_notifications_and_keeps_failures_out_of_receipts(self):
        class Server:
            pid = 42

            def __init__(self, result):
                self.stdin = io.StringIO()
                self.stdout = iter([
                    '{"id":1,"result":{}}',
                    '{"method":"notifications/progress"}',
                    json.dumps({"id": 2, "result": result}),
                ])

            def __enter__(self):
                return self

            def __exit__(self, *_):
                return False

        root, dest = self.directory / "read", self.directory / "write"
        valid = {"content": [{"text": '{"entries":3}'}]}
        for result, good in [(valid, True), ({"isError": True, **valid}, False)]:
            with self.subTest(good=good):
                server = Server(result)
                with patch.object(replay.subprocess, "Popen", return_value=server) as start:
                    with replay.mcp_tools("cli", root, dest, with_pid=True) as (tool, pid):
                        self.assertEqual(pid, server.pid)
                        if good:
                            self.assertEqual(tool("command_run", replay.command("library.reload")), {"entries": 3})
                        else:
                            with self.assertRaises(AssertionError):
                                tool("command_run", replay.command("library.reload"))
                    self.assertTrue(server.stdin.closed)
                    self.assertEqual(start.call_args.args[0][-4:], ["--read-root", root, "--write-root", dest])

    def test_map_export_refuses_product_loss_even_when_cli_reports_success(self):
        output = self.directory / "maps"
        output.mkdir()
        process = MagicMock()
        process.__enter__.return_value = process
        process.returncode = 0

        def fake_start(argv, *, stdout):
            recipe = json.loads(Path(argv[-1]).read_text())
            additions = [step for step in recipe["steps"] if step["id"] == "graph.node.add"]
            for step in additions[:-1]:
                name = step["params"]["params"]["identifier"]
                (output / f"{name}.bmp").write_bytes(name.encode())
            stdout.write(b'{"failed":null}')
            return process

        with patch.object(workflow_replay.subprocess, "Popen", side_effect=fake_start):
            with patch.object(workflow_replay, "wait_peak_kib", return_value=1234):
                with self.assertRaisesRegex(ValueError, "found 15"):
                    workflow_replay.map_export("cli", self.directory)

    def test_edit_history_balances_finished_gestures_with_undos(self):
        commands = []

        @contextmanager
        def fake_mcp(*args, **kwargs):
            def call(name, arguments):
                if name == "package_open":
                    self.assertTrue((self.directory / arguments["path"]).is_file())
                    return {}
                commands.append(arguments["id"])
                return {"entries": 4} if arguments["id"] == "library.reload" else {}
            yield call, 42

        with patch.object(workflow_replay, "uniform_graph", return_value="<graph/>"):
            with patch.object(workflow_replay, "mcp_tools", fake_mcp):
                with patch.object(workflow_replay, "process_kib", return_value={"workingSet": 2048}):
                    receipt = workflow_replay.edit_history("cli", self.directory)
        finishes = [index for index, command in enumerate(commands) if command == "edit.finish"]
        self.assertEqual(receipt["entries"], 4)
        self.assertTrue(finishes)
        self.assertEqual(commands[finishes[-1] + 1 :], ["edit.undo"] * len(finishes))



    def test_preview_rejects_pixel_drift_after_undo(self):
        case = self.directory / "64"
        case.mkdir()

        def simulate(argv, *, drift):
            if argv[1] == "commands":
                return b'[{"id":"view.previewSize"}]'
            program = json.loads(Path(argv[-1]).read_text())
            identifiers = [step["id"] for step in program["steps"]]
            self.assertIn("edit.undo", identifiers)
            self.assertEqual(identifiers.count("graph.cook"), 4)
            results = []
            for index, step in enumerate(identifiers):
                if step == "graph.cook":
                    results.append({"nodes": [{"error": None, "id": 7, "backend": "cpu"}]})
                if step == "session.inspect":
                    stage_index = identifiers[:index].count("session.inspect")
                    changed = stage_index == 2 or (drift and stage_index == 3)
                    results.append({"cookMs": 1, "graph": {"nodes": [
                        {"id": 7, "cooked": {"mean": 0.6 if changed else 0.2}},
                        {"id": 12, "cooked": {"mean": 0.4}},
                    ]}})
            return json.dumps({"failed": None, "results": results}).encode()

        with redirect_stdout(io.StringIO()):
            with patch.object(replay.subprocess, "check_output", side_effect=lambda argv: simulate(argv, drift=False)):
                means = replay.active_preview("fixture-only", case)
            self.assertNotEqual(means["cold"][7], means["edit"][7])
            self.assertEqual(means["cold"], means["undo"])
            with patch.object(replay.subprocess, "check_output", side_effect=lambda argv: simulate(argv, drift=True)):
                with self.assertRaises(AssertionError):
                    replay.active_preview("fixture-only", case)

    def test_archive_receipt_distinguishes_contents_not_member_order(self):
        from zipfile import ZipFile

        def write_archive(name, members):
            archive = self.directory / name
            with ZipFile(archive, "w") as file:
                for member, value in members:
                    file.writestr(member, value)
            return replay.archive_members(archive)

        original = write_archive("a.zip", [("manifest", "paint"), ("asset", "red")])
        reordered = write_archive("b.zip", [("asset", "red"), ("manifest", "paint")])
        changed = write_archive("c.zip", [("asset", "blue"), ("manifest", "paint")])
        self.assertEqual(original, reordered)
        self.assertEqual(original["manifest"], changed["manifest"])
        self.assertNotEqual(original["asset"], changed["asset"])

    def test_cancel_receipts_require_every_checkpoint_in_order_on_expected_backend(self):
        checkpoints = ("before-open", "warm", "submitted", "drained-one", "drained-eight", "recovered", "closed")

        def run_with(stages, reported_backend):
            child = MagicMock()
            child.__enter__.return_value = child
            child.stdout = iter([f"gpu-cancel-adapter {reported_backend} / fixture\n",
                                 *(f"gpu-checkpoint {stage}\n" for stage in stages)])
            child.wait.return_value = 0
            child.stdin = io.StringIO()
            with patch.object(windows_cancel.subprocess, "Popen", return_value=child):
                with patch.object(windows_cancel, "process_kib", return_value={"peakWorkingSet": 42}):
                    with patch.object(windows_cancel, "windows_gpu_kib", return_value=None):
                        receipt = windows_cancel.measure("fixture-only", "vulkan")
            self.assertEqual(child.stdin.getvalue().count("\n"), len(stages))
            return receipt

        receipt = run_with(checkpoints, "Vulkan")
        self.assertEqual(tuple(receipt["stages"]), checkpoints)
        with self.assertRaisesRegex(RuntimeError, "requested backend"):
            run_with(checkpoints, "Dx12")
        with self.assertRaisesRegex(RuntimeError, "requested backend"):
            run_with(checkpoints[:-2] + ("closed", "recovered"), "Vulkan")

    def test_editor_save_receipt_checks_original_bytes_and_reopens_changed_package(self):
        path = self.directory / "material.mcraft"

        @contextmanager
        def fixture_reader(*args):
            def call(name, arguments):
                if name == "package_open":
                    self.assertEqual(arguments["path"], path.name)
                    self.assertEqual(path.read_bytes(), b"edited")
                if arguments.get("id") == "session.inspect":
                    return {"graph": {"nodes": [{"def": "uniform"}, {"def": "blur"}]}}
            yield call

        def run_fixture(corrupt):
            path.write_bytes(b"original")
            attempts = iter([False, True])

            def fake_batch(argv, **kwargs):
                recipe = json.loads(Path(argv[-1]).read_text())
                self.assertEqual(recipe["steps"][-1]["id"], "file.save")
                if next(attempts):
                    path.write_bytes(b"edited")
                    failed = None
                else:
                    if corrupt:
                        path.write_bytes(b"overwritten while held")
                    failed = {"id": "file.save", "error": "sharing violation (os error 32)"}
                return SimpleNamespace(stdout=json.dumps({"failed": failed}).encode())

            with patch.object(windows_save.subprocess, "run", side_effect=fake_batch):
                with patch.object(windows_save, "mcp_tools", fixture_reader):
                    return windows_save.editor_save("fixture-only", path)

        self.assertEqual(run_fixture(False), 32)
        with self.assertRaisesRegex(RuntimeError, "did not preserve"):
            run_fixture(True)


if __name__ == "__main__":
    unittest.main()
