"""Copy the license texts in the packages selected by Cargo for this build."""

import json
import shutil
import sys
from pathlib import Path


def main():
    metadata = json.load(sys.stdin)
    destination = Path(sys.argv[1])
    destination.mkdir(parents=True, exist_ok=True)
    selected = {node["id"] for node in metadata["resolve"]["nodes"]}
    prefixes = ("license", "licence", "copying", "notice", "copyright")
    packages = sorted(metadata["packages"], key=lambda package: (package["name"], package["version"]))
    with (destination / "cargo-dependencies.txt").open("w", encoding="utf-8") as index:
        for package in packages:
            if package["id"] not in selected or package["source"] is None:
                continue
            name = f'{package["name"]}-{package["version"]}'
            upstream = package["repository"] or package["homepage"] or package["source"]
            print(name, package["license"] or "see license file", upstream, file=index)
            root = Path(package["manifest_path"]).parent
            notices = {file for file in root.iterdir() if file.is_file() and file.name.casefold().startswith(prefixes)}
            if package["license_file"]:
                notices.add(root / package["license_file"])
            for notice in sorted(notices):
                folder = destination / name
                folder.mkdir(exist_ok=True)
                shutil.copyfile(notice, folder / notice.name)


if __name__ == "__main__":
    main()
