"""Replay the bundled Bricks 001 parent-size change through the shipping CLI."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

from replay import BUILD_NAMES, release_cli


def replay(cli, directory, export, reference, sizes=(1024, 2048)):
    directory.mkdir(parents=True, exist_ok=False)
    graph = Path(__file__).resolve().parents[2] / "assets/sbs/materials/pbr/bricks_001.sbs"
    steps = []
    cooks = []
    for size in sizes:
        steps.extend([{"id": "graph.size", "params": {"width": size}}, {"id": "edit.finish"}])
        cooks.append((str(size), len(steps)))
        steps.append({"id": "graph.cook"})
        maps = directory / str(size)
        if export and not maps.exists():
            maps.mkdir()
            steps.append({"id": "file.export", "params": {"dir": str(maps), "format": "png", "depth": 16}})
    cooks.append((f"{sizes[-1]} repeat", len(steps)))
    steps.append({"id": "graph.cook"})
    recipe = directory / "resize.json"
    recipe.write_text(json.dumps({"open": str(graph), "steps": steps}, indent=2))
    result = subprocess.run([cli, "batch", recipe], capture_output=True, text=True)
    (directory / "results.json").write_text(result.stdout)
    if result.returncode and not result.stdout:
        result.check_returncode()
    reply = json.loads(result.stdout)
    if reply["failed"] is not None:
        raise ValueError(reply["failed"])
    result.check_returncode()
    for label, index in cooks:
        cook = reply["results"][index]
        nodes = cook["nodes"]
        errors = [node["error"] for node in nodes if node["error"]]
        if errors:
            raise ValueError(errors)
        print(f"{label}: {cook['ms']:.1f} ms, {sum(n['cached'] for n in nodes)}/{len(nodes)} cached, "
              f"{sum(n['backend'] == 'gpu' for n in nodes)} top-level GPU nodes", end="")
        if "gpuOperations" in cook:
            print(f", completed GPU operations including instances: {cook['gpuOperations']}", end="")
        print()
    if export:
        hashes = {str(path.relative_to(directory)): hashlib.sha256(path.read_bytes()).hexdigest()
                  for path in sorted(directory.glob('*/*.png'))}
        for size in sizes:
            if sum(key.startswith(f"{size}/") for key in hashes) != 9:
                raise ValueError(f"Expected nine material outputs at {size}")
        (directory / "hashes.json").write_text(json.dumps(hashes, indent=2))
        if reference and hashes != json.loads((reference / "hashes.json").read_text()):
            raise ValueError("The exported material maps differ from the reference")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", choices=BUILD_NAMES)
    parser.add_argument("new_directory", type=Path)
    parser.add_argument("--sizes", nargs=2, type=int, default=(1024, 2048), metavar=("FROM", "TO"), help="square parent sizes in pixels")
    parser.add_argument("--export", action="store_true", help="export the nine 16-bit PNGs after each first cook")
    parser.add_argument("--reference", type=Path, help="compare the exported maps to an earlier replay of the same sizes")
    args = parser.parse_args()
    cli = release_cli(original=args.build == "original", candidate=args.build == "candidate")
    replay(cli, args.new_directory.resolve(), args.export or args.reference is not None, args.reference, args.sizes)
