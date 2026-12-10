"""Exercise Windows replacement and retry through the shipping package-save interface."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

from replay import BUILD_NAMES, command, mcp_tools, release_cli


def editor_save(cli, path):
    script = path.parent / "edit.json"
    steps = [command("graph.open", graph="Save sharing"), command("graph.node.add", **{"def": "blur"}), command("file.save")]
    script.write_text(json.dumps({"open": str(path), "steps": steps}), encoding="utf8")

    def batch():
        reply = subprocess.run([cli, "batch", script], stdout=subprocess.PIPE, check=False)
        return json.loads(reply.stdout)

    before = path.read_bytes()
    files = {p for p in path.parent.rglob("*") if p.is_file()}
    with path.open("rb") as reader:
        failed = batch()["failed"]
        if not failed or failed["id"] != "file.save":
            raise RuntimeError(f"The editor save did not report the locked destination: {failed}")
        error = re.search(r"\(os error (5|32)\)", failed["error"])
        if not error or reader.read() != before or path.read_bytes() != before:
            raise RuntimeError("The editor save did not preserve the locked file")
        if {p for p in path.parent.rglob("*") if p.is_file()} != files:
            raise RuntimeError("The editor save left a staging file")
    if batch()["failed"] is not None or path.read_bytes() == before:
        raise RuntimeError("The editor save did not replace the file after the reader closed")
    with mcp_tools(cli, path.parent, path.parent) as other:
        other("package_open", {"path": path.name})
        other("command_run", command("graph.open", graph="Save sharing"))
        nodes = other("command_run", command("session.inspect"))["graph"]["nodes"]
    if [node["def"] for node in nodes] != ["uniform", "blur"]:
        raise RuntimeError("The edit made by the ordinary file.save command did not reopen")
    return int(error[1])


def run(cli, root, suffix):
    root.mkdir(parents=True, exist_ok=False)
    path = root / f"material.{suffix}"
    with mcp_tools(cli, root, root) as tool:
        tool("command_run", command("file.new", template="empty", name="Save sharing", newPackage=True))
        tool("package_save", {"path": path.name})
        before = path.read_bytes()
        names = {p.relative_to(root) for p in root.rglob("*")}
        tool("command_run", command("graph.node.add", **{"def": "uniform"}))
        # A CRT reader permits data sharing but withholds delete sharing on Windows.
        with path.open("rb") as reader:
            try:
                tool("package_save", {"path": path.name})
            except AssertionError as e:
                match = re.search(r"\(os error (\d+)\)", str(e))
                if not match or int(match[1]) not in (5, 32):
                    raise
                error = int(match[1])
            else:
                raise RuntimeError("Replacement unexpectedly succeeded while the reader was open")
            if reader.read() != before or path.read_bytes() != before:
                raise RuntimeError("Failed replacement changed the saved bytes")
            if {p.relative_to(root) for p in root.rglob("*")} != names:
                raise RuntimeError("Failed replacement left a staged file")
        tool("package_save", {"path": path.name})
        after = path.read_bytes()
    with mcp_tools(cli, root, root) as other:
        other("package_open", {"path": path.name})
        other("command_run", command("graph.open", graph="Save sharing"))
        nodes = other("command_run", command("session.inspect"))["graph"]["nodes"]
    if after == before or [n["def"] for n in nodes] != ["uniform"]:
        raise RuntimeError("The retry did not persist the edited material")
    return {"format": suffix, "error": error, "editorSaveError": editor_save(cli, path), "oldSha256": hashlib.sha256(before).hexdigest(),
            "retriedSha256": hashlib.sha256(after).hexdigest(), "reopenedNodes": len(nodes)}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("build", choices=BUILD_NAMES)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    if os.name != "nt":
        p.error("Windows file sharing is required")
    binary = release_cli(original=args.build == "original", candidate=args.build == "candidate")
    for suffix in ("sbs", "mcraft"):
        print(json.dumps(run(binary, args.output.resolve() / suffix, suffix)))
