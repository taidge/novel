"""Guard the model-only consumer against new direct dependencies or enabled features."""
from pathlib import Path
import re
import subprocess


# Changing the model's dependency budget should be an explicit review decision.
ALLOWED = {"anyhow", "serde", "serde_json", "toml"}
HEAVY = {
    "clap", "notify", "tokio", "salvo", "pulldown-cmark", "syntect", "rayon",
    "minijinja", "tera", "handlebars", "image", "grass",
}


def check(tree):
    rows = tree.splitlines()
    direct = [row for row in rows if re.match(r"1[^0-9]", row)]
    if len(direct) != 1 or not direct[0].startswith("1novel-core ") or not direct[0].endswith("|"):
        raise SystemExit(f"Expected only novel-core with no features, got {direct}")
    packages = [re.match(r"(\d+)([^ ]+) ", row).groups() for row in rows]
    if leaked := {name for _, name in packages} & HEAVY:
        raise SystemExit(f"Engine or CLI dependencies in model graph: {sorted(leaked)}")
    dependencies = {name for depth, name in packages if depth == "2"}
    if extra := dependencies - ALLOWED:
        raise SystemExit(f"Unexpected model dependencies: {sorted(extra)}")


if __name__ == "__main__":
    check(subprocess.check_output(
        ["cargo", "tree", "--locked", "-p", "library-consumer", "-e", "normal,build",
         "--prefix", "depth", "--format", "{p}|{f}"],
        cwd=Path(__file__).resolve().parents[1], text=True,
    ))
