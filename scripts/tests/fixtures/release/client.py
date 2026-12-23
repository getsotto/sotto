"""Serve only the commands configured by the offline release rehearsal."""

import json
import os
from pathlib import Path
import shutil
import sys


def main():
    root = Path(os.environ["REHEARSAL"])
    assets = root / "assets"
    client = Path(sys.argv[0]).name
    args = sys.argv[1:]
    tag = "v1.2.3"
    repo = "getsotto/sotto"

    if client == "gh" and args[:-1] == ["release", "download", tag, "--repo", repo, "--dir"]:
        shutil.copytree(assets, args[-1], dirs_exist_ok=True)
        return 0
    if client == "curl" and len(args) == 4 and args[:2] == ["-fsSL", "-o"]:
        prefix = f"https://github.com/{repo}/releases/download/{tag}/"
        name = Path(args[2]).name
        if args[3] == prefix + name and (assets / name).is_file():
            shutil.copyfile(assets / name, args[2])
            return 0

    # Match file operands by name only if the caller supplied the actual fixture bytes.
    for index, arg in enumerate(args):
        path = Path(arg)
        if path.is_absolute() and path.is_relative_to(root):
            if path.is_file() and (assets / path.name).is_file():
                if path.read_bytes() == (assets / path.name).read_bytes():
                    args[index] = path.name

    key = json.dumps([client, *args])
    replies = json.loads((root / "replies.json").read_text())
    if key in replies:
        reply = replies[key]
        if reply is None:
            return 1
        sys.stdout.write(reply)
        return 0
    with (root / "unexpected").open("a") as log:
        print(key, file=log)
    return 2


if __name__ == "__main__":
    sys.exit(main())
